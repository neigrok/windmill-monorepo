import DomainKit
import SyncAPI
import SyncCore
import SyncSchema

public struct Page: ProductEntity, Writable, Equatable {
  public static let type = Journal.Types.page
  public static let scope = Journal.scope

  public let day: LocalDay
  public let document: PageDocument

  public init(day: LocalDay, document: PageDocument) {
    self.day = day
    self.document = document
  }

  public init(_ fields: Fields) throws(DecodeError) {
    guard let day = ID<Page>(fields.id).day else { throw DecodeError(type: Page.type, field: "id", reason: "no day of the Gregorian calendar") }
    self.day = day
    document = PageDocument(body: fields.text("body"), mood: try fields.optionalInt("mood"), energy: try fields.optionalInt("energy"),
                            source: try fields.string("source", default: Journal.Defaults.Page.source))
  }

  public var id: ID<Page> { ID(day) }
  public var fields: [String: JSON] { document.fields }

  public static let checks: [Check<Page>] = [
    Check("body") { page, _ in _ = try JournalRules.body.apply(page.document.body, at: "body") as String },
    Check("mood") { page, _ in _ = try JournalRules.mood.apply(page.document.mood, at: "mood") as Int? },
    Check("energy") { page, _ in _ = try JournalRules.energy.apply(page.document.energy, at: "energy") as Int? },
    Check("source") { page, _ in _ = try JournalRules.source.apply(page.document.source, at: "source") as String },
  ]
}

public struct PageDocument: Equatable, Sendable {
  public var body: String
  public var mood: Int?
  public var energy: Int?
  public var source: String

  public init(body: String = "", mood: Int? = nil, energy: Int? = nil, source: String = Journal.Defaults.Page.source) {
    self.body = body
    self.mood = mood
    self.energy = energy
    self.source = source
  }

  // The day's page as the device draws it: one without writing keeps its answers, and a day with no page is an empty one.
  public static func drawn(_ read: Reader, on day: LocalDay) throws -> PageDocument {
    guard let record = try read.repository(Page.self).record(ID(day), in: .drawn) else { return PageDocument() }
    return try Page(Fields(record)).document
  }

  // Writing is a character that is no ECMAScript whitespace.
  public var isWritten: Bool { !TextWhitespace.isBlank(body) }

  public var fields: [String: JSON] { ["body": .string(body), "mood": .of(mood), "energy": .of(energy), "source": .string(source)] }

  // The names of the fields that differ from `other`'s, byte for byte. The values themselves are compared and not their JSON, for
  // the canvas compares its earlier pages each time it is drawn.
  public func changed(from other: PageDocument) -> [String] {
    var names: [String] = []
    if !body.utf8.elementsEqual(other.body.utf8) { names.append("body") }
    if mood != other.mood { names.append("mood") }
    if energy != other.energy { names.append("energy") }
    if !source.utf8.elementsEqual(other.source.utf8) { names.append("source") }
    return names
  }

  public static func == (a: PageDocument, b: PageDocument) -> Bool { a.changed(from: b).isEmpty }
}

public enum EchoQuote {
  public static func locate(body: String, text: String, occurrenceHint: Int? = nil) -> Range<Int>? {
    // Character equality is canonically equivalent; indices still address the unchanged body.
    guard !text.isEmpty, let first = body.firstRange(of: text) else { return nil }
    var selected = first
    for _ in 0..<max(0, occurrenceHint ?? 0) {
      guard let next = body[selected.upperBound...].firstRange(of: text) else {
        selected = first
        break
      }
      selected = next
    }
    return selected.lowerBound.utf16Offset(in: body)..<selected.upperBound.utf16Offset(in: body)
  }
}

public struct JournalState: ProductEntity, Writable, Equatable {
  public static let type = Journal.Types.journalState
  public static let scope = Journal.scope
  static let names = ["placeholder", "privacyLine", "firstPage", "scales"]

  public let id = ID<JournalState>(RecordID("journalState"))
  public let placeholder: String
  public let privacyLine: String
  public let firstPage: String
  public let scales: String

  public init(placeholder: String = Journal.Defaults.JournalState.placeholder, privacyLine: String = Journal.Defaults.JournalState.privacyLine,
              firstPage: String = Journal.Defaults.JournalState.firstPage, scales: String = Journal.Defaults.JournalState.scales) {
    self.placeholder = placeholder
    self.privacyLine = privacyLine
    self.firstPage = firstPage
    self.scales = scales
  }

  public init(retiring names: [String]) {
    let value = { (name: String) -> String in names.contains(name) ? "retired" : "pending" }
    self.init(placeholder: value("placeholder"), privacyLine: value("privacyLine"), firstPage: value("firstPage"), scales: value("scales"))
  }

  public init(_ fields: Fields) throws(DecodeError) {
    placeholder = try fields.string("placeholder", default: Journal.Defaults.JournalState.placeholder)
    privacyLine = try fields.string("privacyLine", default: Journal.Defaults.JournalState.privacyLine)
    firstPage = try fields.string("firstPage", default: Journal.Defaults.JournalState.firstPage)
    scales = try fields.string("scales", default: Journal.Defaults.JournalState.scales)
  }

  // The state as the device draws it, every field pending where it holds none.
  static func drawn(_ read: Reader) throws -> JournalState {
    try read.repository(JournalState.self).find(ID(RecordID("journalState")), in: .drawn) ?? JournalState()
  }

  public var fields: [String: JSON] {
    ["placeholder": .string(placeholder), "privacyLine": .string(privacyLine), "firstPage": .string(firstPage), "scales": .string(scales)]
  }

  public var retired: [String] { JournalState.names.filter { fields[$0] == "retired" } }

  static let specs = names.map { ChoiceSpec("\(type).\($0)", values: ["pending", "retired"]) }

  public static let checks: [Check<JournalState>] = zip(names, specs).map { name, spec in
    Check(name) { state, _ in
      guard case .string(let value)? = state.fields[name] else { throw Violation(rule: spec.path, path: Path(name), reason: .notOneOf) }
      _ = try spec.apply(value, at: Path(name)) as String
    }
  }
}

public enum JournalRules {
  public static let body = TextSpec("page.body", unit: .bytes, min: 0, max: 131_072, trim: false, nfc: false)
  public static let mood = NumberSpec("page.mood", min: 0, max: 10, integer: true)
  public static let energy = NumberSpec("page.energy", min: 0, max: 10, integer: true)
  public static let source = ChoiceSpec("page.source", values: ["typed", "spoken"])

  public static let book = RuleBook(registry: Journal.registry, entities: [Page.self, JournalState.self], rules: [
    .local(body), .local(mood), .local(energy), .local(source), .local("journalState", subject: JournalState.type),
  ] + JournalState.specs.map { .local($0) })
}

public enum JournalRefusal: ProductRefusal, Equatable {
  case invalid(Violation), tooLarge, other(Refused)

  public init(_ violation: Violation) { self = .invalid(violation) }

  public init(_ refused: Refused) { self = refused.code == .tooLarge ? .tooLarge : .other(refused) }

  public var isGeneric: Bool {
    switch self {
    case .other: true
    case .invalid, .tooLarge: false
    }
  }
}
