import DomainKit
import SyncAPI
import SyncCore
import SyncSchema

// Typing kept until a save takes it, and the page it was typed over: nil where that was the account's own. A row that says
// none, an older build's included, was typed over an empty page, so its words join whatever page stands.
public struct EditorDraft: Sendable {
  public static let key = "pendingClaim:__editorDraft__"
  public let day: LocalDay
  public let document: PageDocument
  public let typedOver: PageDocument?

  public init(day: LocalDay, document: PageDocument, typedOver: PageDocument? = PageDocument()) {
    self.day = day; self.document = document; self.typedOver = typedOver
  }

  public init(json: JSON) throws {
    guard let day = LocalDay(try json.member("day").asString()) else { throw JSONError.shape("invalid draft day") }
    self.day = day; document = try PageDocument(json: json.member("document"))
    typedOver = switch json["typedOver"] {
    case nil: PageDocument()
    case .null?: nil
    case let page?: try PageDocument(json: page)
    }
  }

  public var json: JSON {
    var row: JSON.Object = ["day": .string(day.text), "document": .object(JSON.Object(uniqueKeysWithValues: document.fields.map { ($0.key, $0.value) }))]
    if typedOver != PageDocument() {
      row["typedOver"] = typedOver.map { .object(JSON.Object(uniqueKeysWithValues: $0.fields.map { ($0.key, $0.value) })) } ?? .null
    }
    return .object(row)
  }

  public static func adopt(_ incoming: EditorDraft?, current: EditorDraft?) -> (current: EditorDraft?, recovered: EditorDraft?) {
    guard let current else { return (incoming, nil) }
    guard let incoming else { return (current, nil) }
    if current.day == incoming.day && current.document == incoming.document { return (current, nil) }
    return (current, incoming)
  }
}

public struct PreserveEditorDraft: Action {
  public typealias Refusal = JournalRefusal
  public let scope = Journal.scope
  public let draft: EditorDraft
  public init(day: LocalDay, document: PageDocument, typedOver: PageDocument? = PageDocument()) {
    draft = EditorDraft(day: day, document: document, typedOver: typedOver)
  }
  public func load(_ read: Reader) throws -> Void {}
  public func decide(_ loaded: Void, ids: IDSource) throws(Violation) -> Decision<Void, JournalRefusal> {
    var plan = Plan(); plan.device(EditorDraft.key, draft.json)
    return .write(plan)
  }
}

public struct SavePageCommand: ServerCommand {
  public static let name = Journal.Commands.savePage
  public static let source = ChoiceSpec("journal.savePage.source", values: ["typed", "spoken"])
  public static let actor = TextSpec("journal.savePage.stamp.actor", unit: .bytes, min: 0, max: 64, trim: false, nfc: false)
  public static let specs: [any ValueSpec] = [JournalRules.body, source, actor]
  public let args: [String: JSON]
  public init(day: LocalDay, document: PageDocument, stamp: JSON) throws(Violation) {
    try JournalRules.check(document)
    if case .string(let actor)? = stamp["actor"] { _ = try Self.actor.apply(actor, at: "stamp.actor") as String }
    guard ContentClock.valid(stamp) else { throw Violation(rule: "journal.documentStamp", path: "stamp", reason: .custom("invalidStamp")) }
    args = document.fields.merging(["day": .string(day.text), "stamp": stamp]) { $1 }
  }
}

public struct ClaimPageCommand: ServerCommand {
  public static let name = Journal.Commands.claimPage
  public static let body = TextSpec("journal.claimPage.body", unit: .bytes, min: 0, max: 131_072, trim: false, nfc: false)
  public static let source = ChoiceSpec("journal.claimPage.source", values: ["typed", "spoken"])
  public static let claimId = TextSpec("journal.claimPage.claimId", unit: .bytes, min: 1, max: 128, trim: false, nfc: false)
  public static let specs: [any ValueSpec] = [body, source, claimId]
  public let args: [String: JSON]
  public init(day: LocalDay, document: PageDocument, claimId: String) throws(Violation) {
    try JournalRules.check(document, body: Self.body, source: Self.source)
    _ = try Self.claimId.apply(claimId, at: "claimId") as String
    args = document.fields.merging(["day": .string(day.text), "claimId": .string(claimId)]) { $1 }
  }
}

public struct PendingClaim: Sendable {
  public let day: LocalDay
  public let claimId: String
  public let base: PageDocument
  public var latest: PageDocument
  public var touched: [String]
  public var retirements: [String: JSON]
  public var result: JSON?
  public var refusal: JSON?
  public var key: String { "pendingClaim:\(claimId)" }

  public init(day: LocalDay, claimId: String, document: PageDocument, retirements: [String: JSON]) {
    self.day = day; self.claimId = claimId; base = document; latest = document
    touched = []; self.retirements = retirements; result = nil; refusal = nil
  }

  public init(json: JSON) throws {
    guard let day = LocalDay(try json.member("day").asString()) else { throw JSONError.shape("invalid pending day") }
    self.day = day; claimId = try json.member("claimId").asString()
    base = try PageDocument(json: json.member("base")); latest = try PageDocument(json: json.member("latest"))
    touched = try json.member("touched").asArray().map { try $0.asString() }
    retirements = try Dictionary(uniqueKeysWithValues: json.member("retirements").asObject().members)
    let result = try json.member("claimResult"), refusal = try json.member("refusal")
    self.result = result.isNull ? nil : result; self.refusal = refusal.isNull ? nil : refusal
  }

  public var json: JSON {
    ["day": .string(day.text), "claimId": .string(claimId), "base": .object(JSON.Object(uniqueKeysWithValues: base.fields.map { ($0.key, $0.value) })),
      "latest": .object(JSON.Object(uniqueKeysWithValues: latest.fields.map { ($0.key, $0.value) })), "touched": .array(touched.map(JSON.string)),
      "retirements": .object(JSON.Object(uniqueKeysWithValues: retirements.map { ($0.key, $0.value) })), "claimResult": result ?? .null, "refusal": refusal ?? .null]
  }

  public mutating func edit(_ document: PageDocument, retiring: [String: JSON]) {
    for name in document.changed(from: latest) where !touched.contains(name) { touched.append(name) }
    latest = document; retirements.merge(retiring) { $1 }
  }

  // The page the account's day holds with a claim's edits worked in: the words joined account first, each other field as it was
  // touched here, `latest`'s differences from `base` unless told, or as the account has it. A confirmed spoken page stays spoken,
  // and a page left without words is the emptied one.
  static func reconcile(_ account: PageDocument, base: PageDocument, latest: PageDocument, touched: [String]? = nil) -> PageDocument {
    let touched = touched ?? latest.changed(from: base)
    let body = touched.contains("body") ? JournalWriting.reconcileBody(account.body, base: base.body, latest: latest.body) : account.body
    let reconciled = PageDocument(body: body, mood: touched.contains("mood") ? latest.mood : account.mood,
      energy: touched.contains("energy") ? latest.energy : account.energy,
      source: touched.contains("source") && account.source != "spoken" ? latest.source : account.source)
    return reconciled.hasText ? reconciled : PageDocument()
  }
}

public struct JournalWriteState: Sendable {
  let moment: Moment
  let actor: String
  let anonymous: Bool
  let clock: JSON?
  let page: Record?
  let state: JournalState
  let pending: [PendingClaim]
  // The day's page as the device holds it: its pending claim's latest, else the drawn page.
  let held: PageDocument?
  let claimStands: Bool
  // Whether a save of the day is a contribution the account joins to its own page: written signed out, or on a day the first
  // pull has not brought yet and this device holds nothing for, no save of its own on the way included.
  let contributes: Bool
  let editorDraft: EditorDraft?
  let commands: [QueuedCommand]
  let checkpoint: ScopeCheckpoint

  public init(_ read: Reader, day: LocalDay) throws {
    moment = read.moment; actor = read.actor; anonymous = read.isAnonymous
    clock = try read.device("contentClock"); page = try read.confirmed(Page.self, ID(day))
    state = try read.repository(JournalState.self).find(ID(RecordID("journalState")), in: .drawn) ?? JournalState()
    let deviceRows = try read.devices(prefix: "pendingClaim:")
    pending = try deviceRows.members.filter { $0.key != EditorDraft.key }.map { try PendingClaim(json: $0.value) }
    held = try pending.first(where: { $0.day == day })?.latest ?? read.repository(Page.self).find(ID(day), in: .drawn)?.document
    claimStands = pending.contains { $0.day == day }
    let holdsNothing = held == nil
    contributes = try read.isAnonymous || (holdsNothing && !read.firstPullComplete())
    editorDraft = try deviceRows[EditorDraft.key].map(EditorDraft.init(json:))
    commands = try read.commands(); checkpoint = try read.checkpoint()
  }

  // The day's page as an editor draws it where it is not the account's own: its claim's, or one the account has yet to join.
  public var claimed: PageDocument? { claimStands || contributes ? held ?? PageDocument() : nil }
}

// The day's claims written signed out, none sent, which a newer claim replaces and a delete takes back.
struct UnsentClaims {
  let gestures: [String]
  let claims: [PendingClaim]

  init(on day: LocalDay, in loaded: JournalWriteState) throws(Violation) {
    let queued = loaded.commands.filter { $0.command.name == Journal.Commands.claimPage && $0.command.args["day"] == .string(day.text) }
    guard queued.allSatisfy(\.canSupersede) else { throw Violation(rule: "journal.claim", path: "day", reason: .custom("claimInFlight")) }
    gestures = queued.map(\.gestureId)
    claims = loaded.pending.filter { $0.day == day }
  }

  // The invitations the claims retired, which outlive them.
  var retirements: [String: JSON] { claims.reduce(into: [:]) { retired, claim in retired.merge(claim.retirements) { $1 } } }

  func withdraw(from plan: inout Plan) {
    plan.supersede(gestures)
    for claim in claims { plan.device(claim.key, nil) }
  }
}

// What a save of a day's page answers: the claim that holds its words, nil where the account's page takes them, and the page
// the next words are typed over, these words themselves, nil where that is the account's own.
public struct SavedPage: Equatable, Sendable {
  public let claimId: String?
  public let typedOver: PageDocument?
}

// Local saves are durable commands; a bound day with an outstanding claim remains in its pending record. `typedOver` is the
// page the words were typed over where that was not the account's own; they are worked into the page that stands now as edits
// of that one, so a page the editor never showed, the account's read only now or another claim's, keeps its words.
public struct SavePage: Action {
  public typealias Refusal = JournalRefusal
  public let scope = Journal.scope
  public let day: LocalDay
  public let document: PageDocument
  public let retirements: [String]
  public let typedOver: PageDocument?
  public init(day: LocalDay, document: PageDocument, retiring: [String] = [], typedOver: PageDocument? = nil) {
    self.day = day
    self.document = document
    retirements = retiring
    self.typedOver = typedOver
  }
  public func load(_ read: Reader) throws -> JournalWriteState { try JournalWriteState(read, day: day) }

  public func decide(_ loaded: JournalWriteState, ids: IDSource) throws(Violation) -> Decision<SavedPage, JournalRefusal> {
    guard day == loaded.moment.today else { throw Violation(rule: "journal.day", path: "day", reason: .custom("readOnlyDay")) }
    let typed = self.document.hasText ? self.document : PageDocument()
    var joined: PageDocument?
    if let typedOver, let held = loaded.held { joined = PendingClaim.reconcile(held, base: typedOver, latest: typed) }
    let document = joined ?? typed
    let nextOver = loaded.claimed == nil && typedOver == nil ? nil : typed
    try JournalRules.check(document, body: loaded.contributes ? ClaimPageCommand.body : JournalRules.body,
      source: loaded.contributes ? ClaimPageCommand.source : SavePageCommand.source)
    var retiring = JournalWriting.retired(loaded.state)
    for field in retirements {
      guard loaded.state.fields[field] != nil else { throw Violation(rule: "journalState", path: Path(field), reason: .custom("unknownState")) }
      retiring[field] = "retired"
    }
    // Nothing to save: words that leave the page they join as it is, emptied again before it was read, or none over a day this
    // device holds none for, which would only write over another device's, not yet pulled.
    let joinsNothing = loaded.claimed == nil && joined != nil && joined == loaded.held
    let nothingOverNothing = !document.isWritten && loaded.held?.isWritten != true && !loaded.claimStands &&
      !loaded.commands.contains { $0.command.args["day"] == .string(day.text) }
    if joinsNothing || nothingOverNothing {
      var plan = Plan()
      if loaded.editorDraft != nil { plan.device(EditorDraft.key, nil) }
      try JournalWriting.retire(retiring, in: &plan, at: loaded.moment)
      return .write(plan, SavedPage(claimId: nil, typedOver: nextOver))
    }

    if document.hasText { retiring["placeholder"] = "retired" }
    if document.isWritten { retiring["privacyLine"] = "retired"; retiring["firstPage"] = "retired" }
    if document.mood != nil || document.energy != nil { retiring["scales"] = "retired" }
    if !loaded.anonymous, var pending = loaded.pending.first(where: { $0.day == day }) {
      pending.edit(document, retiring: retiring)
      var plan = Plan(); plan.device(pending.key, pending.json)
      if loaded.editorDraft != nil { plan.device(EditorDraft.key, nil) }
      return .write(plan, SavedPage(claimId: pending.claimId, typedOver: nextOver))
    }
    if loaded.contributes {
      let unsent = try UnsentClaims(on: day, in: loaded)
      retiring.merge(unsent.retirements) { $1 }
      var plan = Plan()
      var claimId: String?
      if document.isWritten {
        let claim = PendingClaim(day: day, claimId: ids.opaqueID(), document: document, retirements: retiring)
        plan = try Plan(running: ClaimPageCommand(day: day, document: document, claimId: claim.claimId),
          predicting: [JournalWriting.prediction(day: day, document: document)])
        plan.device(claim.key, claim.json)
        claimId = claim.claimId
      }
      unsent.withdraw(from: &plan)
      if loaded.editorDraft != nil { plan.device(EditorDraft.key, nil) }
      try JournalWriting.retire(retiring, in: &plan, at: loaded.moment)
      return .write(plan, SavedPage(claimId: claimId, typedOver: nextOver))
    }
    var plan = try JournalWriting.savePlan(document, on: day, over: loaded)
    if loaded.editorDraft != nil { plan.device(EditorDraft.key, nil) }
    try JournalWriting.retire(retiring, in: &plan, at: loaded.moment)
    return .write(plan, SavedPage(claimId: nil, typedOver: nextOver))
  }
}

// Words alone over the day's page as the device holds it: its ratings, another surface's included, and its source when spoken; an emptied page goes whole.
public struct SaveWords: Action {
  public typealias Refusal = JournalRefusal
  public let scope = Journal.scope
  public let day: LocalDay
  public let body: String
  public let source: String
  public let retirements: [String]
  public let typedOver: PageDocument?
  public init(day: LocalDay, body: String, source: String = "typed", retiring: [String] = [], typedOver: PageDocument? = nil) {
    self.day = day; self.body = body; self.source = source; retirements = retiring; self.typedOver = typedOver
  }
  public func load(_ read: Reader) throws -> JournalWriteState { try JournalWriteState(read, day: day) }

  public func decide(_ loaded: JournalWriteState, ids: IDSource) throws(Violation) -> Decision<SavedPage, JournalRefusal> {
    let held = loaded.held
    // A page Talk has written into stays spoken under typing (Journal Talk §5.3).
    let document = PageDocument(body: body, mood: held?.mood, energy: held?.energy, source: held?.source == "spoken" ? "spoken" : source)
    return try SavePage(day: day, document: document, retiring: retirements, typedOver: typedOver).decide(loaded, ids: ids)
  }
}

// A day's page removed whole, today's or an earlier day's: to the account, the save of an emptied page (engine A.3).
public struct DeletePage: Action {
  public typealias Refusal = JournalRefusal
  public let scope = Journal.scope
  public let day: LocalDay
  public init(day: LocalDay) { self.day = day }
  public func load(_ read: Reader) throws -> JournalWriteState { try JournalWriteState(read, day: day) }

  public func decide(_ loaded: JournalWriteState, ids: IDSource) throws(Violation) -> Decision<Void, JournalRefusal> {
    guard day <= loaded.moment.today else { throw Violation(rule: "journal.day", path: "day", reason: .custom("future")) }
    let pageStands = loaded.held?.isWritten == true
    let draftStands = loaded.editorDraft?.day == day
    guard pageStands || draftStands else { return .unchanged(()) }

    let claims = loaded.pending.filter { $0.day == day }
    var plan = Plan()
    var retiring: [String: JSON] = [:]
    if loaded.anonymous {
      let unsent = try UnsentClaims(on: day, in: loaded)
      unsent.withdraw(from: &plan)
      retiring = unsent.retirements
    } else if claims.isEmpty {
      if pageStands { plan = try JournalWriting.savePlan(PageDocument(), on: day, over: loaded) }
    } else {
      // Words the account refused stand on this device alone, so they go with their claim.
      for claim in claims where claim.refusal != nil {
        plan.device(claim.key, nil)
        retiring.merge(claim.retirements) { $1 }
      }
      // A claim on its way to the account keeps its record, edited to the emptied page its reconciliation saves.
      for var claim in claims where claim.refusal == nil {
        claim.edit(PageDocument(), retiring: [:])
        plan.device(claim.key, claim.json)
      }
    }

    if draftStands { plan.device(EditorDraft.key, nil) }
    try JournalWriting.retire(retiring, in: &plan, at: loaded.moment)
    return .write(plan)
  }
}

public struct ClaimPage: Action {
  public typealias Refusal = JournalRefusal
  public let scope = Journal.scope
  let save: SavePage
  public init(day: LocalDay, document: PageDocument, retiring: [String] = []) { save = SavePage(day: day, document: document, retiring: retiring) }
  public func load(_ read: Reader) throws -> JournalWriteState { try save.load(read) }
  public func decide(_ loaded: JournalWriteState, ids: IDSource) throws(Violation) -> Decision<SavedPage, JournalRefusal> {
    guard loaded.anonymous else { throw Violation(rule: "journal.claim", path: "day", reason: .custom("boundClaim")) }
    return try save.decide(loaded, ids: ids)
  }
}

// A claim the account has answered, worked into its day's page. Typing no save has taken, `unsaved` in the editor or kept as
// the day's draft, is the claim's own: the claim stays until it is saved.
public struct ReconcileClaim: Action {
  public typealias Refusal = JournalRefusal
  public let scope = Journal.scope
  public let day: LocalDay
  public let claimId: String
  public let unsaved: Bool
  public init(day: LocalDay, claimId: String, unsaved: Bool) { self.day = day; self.claimId = claimId; self.unsaved = unsaved }
  public func load(_ read: Reader) throws -> JournalWriteState { try JournalWriteState(read, day: day) }

  public func decide(_ loaded: JournalWriteState, ids: IDSource) throws(Violation) -> Decision<Bool, JournalRefusal> {
    guard var pending = loaded.pending.first(where: { $0.claimId == claimId }) else { return .unchanged(false) }
    let unsaved = unsaved || loaded.editorDraft?.day == day
    if pending.refusal != nil {
      // A refused claim holds its day for the words this device alone keeps; emptied, it holds none, and leaves.
      guard JournalWriting.editorTakesPage(pending.latest, unsaved: unsaved) else { return .unchanged(false) }
      var plan = Plan()
      try JournalWriting.retire(pending.retirements, in: &plan, at: loaded.moment)
      plan.device(pending.key, nil)
      return .write(plan, true)
    }

    guard !unsaved, let result = pending.result, let epoch = try? result.member("epoch").asString(),
          let seq = try? result.member("seq").asInteger() else { return .unchanged(false) }
    if let current = loaded.checkpoint.epoch, current != epoch {
      let outstanding = loaded.commands.contains { $0.command.name == Journal.Commands.claimPage && $0.command.args["claimId"] == .string(claimId) }
      var plan = outstanding ? Plan() : try Plan(running: ClaimPageCommand(day: day, document: pending.base, claimId: claimId))
      pending.result = nil; plan.device(pending.key, pending.json)
      return .write(plan, false)
    }
    guard loaded.checkpoint.epoch == epoch, let covered = loaded.checkpoint.cleanSeq, covered >= seq, let row = loaded.page else { return .unchanged(false) }
    var plan = Plan()
    if !pending.touched.isEmpty {
      let account = PageDocument(body: row.texts["body"]?.text ?? "", mood: row.values["mood"].flatMap { try? Int($0.asInteger()) },
        energy: row.values["energy"].flatMap { try? Int($0.asInteger()) }, source: (try? row.values["source"]?.asString()) ?? "typed")
      let document = PendingClaim.reconcile(account, base: pending.base, latest: pending.latest, touched: pending.touched)
      plan = try JournalWriting.savePlan(document, on: day, over: loaded)
    }
    try JournalWriting.retire(pending.retirements, in: &plan, at: loaded.moment)
    plan.device(pending.key, nil)
    return .write(plan, true)
  }
}

public enum JournalWriting {
  public static let pendingWork: PendingDeviceWork = { product, rows in
    guard product == "journal" else { return [] }
    return rows.members.compactMap { key, value in
      if key == EditorDraft.key { return key }
      guard key.hasPrefix("pendingClaim:"), let pending = try? PendingClaim(json: value),
            !pending.touched.isEmpty || !pending.retirements.isEmpty else { return nil }
      return key
    }
  }

  // Install this product binding on Store; it runs before the generic result handler in the same transaction.
  public static let resultWrites: CommandResultDeviceWrites = { command, result, epoch, rows in
    guard command.name == Journal.Commands.claimPage, let id = try? command.args.member("claimId").asString(),
          var pending = try? rows["pendingClaim:\(id)"]?.asObject() else { return [] }
    switch result.verdict {
    case .ok(let seq, _): pending["claimResult"] = ["seq": JSON(seq), "epoch": .string(epoch)]
    case .refused(let code) where code != .clockSkew && code != .baseUnknown: pending["refusal"] = code.json
    case .refused: break
    }
    return [DeviceWrite(key: "pendingClaim:\(id)", value: .object(pending))]
  }

  // An editor takes the page the store holds for its day exactly when it holds no writing and nothing typed in it is unsaved.
  // What is typed next is saved over the whole page, so an account's page that stands is the one on the screen.
  public static func editorTakesPage(_ document: PageDocument, unsaved: Bool) -> Bool { !unsaved && !document.hasText }

  static func retired(_ state: JournalState) -> [String: JSON] { state.fields.filter { $0.value == "retired" } }
  static func retire(_ fields: [String: JSON], in plan: inout Plan, at moment: Moment) throws(Violation) {
    guard !fields.isEmpty else { return }
    let state = JournalState(placeholder: fields["placeholder"] == "retired" ? "retired" : "pending",
      privacyLine: fields["privacyLine"] == "retired" ? "retired" : "pending", firstPage: fields["firstPage"] == "retired" ? "retired" : "pending", scales: fields["scales"] == "retired" ? "retired" : "pending")
    plan.create(try Valid(state, fields: fields.keys.sorted(), at: moment), fields: fields.keys.sorted())
  }
  static func prediction(day: LocalDay, document: PageDocument, stamp: JSON? = nil) -> Prediction {
    var fields = document.fields; fields["body"] = nil; fields["documentStamp"] = stamp
    return .write(Page.self, ID(day), fields, texts: ["body": document.body])
  }

  // The day's page saved whole to the account, stamped past the page and the clock this device has observed.
  static func savePlan(_ document: PageDocument, on day: LocalDay, over loaded: JournalWriteState) throws(Violation) -> Plan {
    let stamp: JSON
    do {
      stamp = try ContentClock.next(pair: loaded.clock, observed: loaded.page?.values["documentStamp"], now: loaded.moment.now.ms, actor: loaded.actor)
    } catch { throw Violation(rule: "journal.contentClock", path: "stamp", reason: .custom("exhausted")) }
    var plan = try Plan(running: SavePageCommand(day: day, document: document, stamp: stamp),
      predicting: [prediction(day: day, document: document, stamp: stamp)])
    plan.device("contentClock", ContentClock.pair(stamp))
    return plan
  }

  public static func reconcileBody(_ joined: String, base: String, latest: String) -> String {
    if joined.utf8.elementsEqual(base.utf8) { return latest }
    let suffix = "\n\n" + trim(base, leading: true)
    if !trim(trim(base, leading: true), leading: false).isEmpty && joined.utf8.suffix(suffix.utf8.count).elementsEqual(suffix.utf8) {
      return claimBody(String(decoding: joined.utf8.dropLast(suffix.utf8.count), as: UTF8.self), latest)
    }
    return claimBody(joined, latest)
  }

  public static func claimBody(_ account: String, _ here: String) -> String {
    let a = trim(trim(account, leading: true), leading: false), h = trim(trim(here, leading: true), leading: false)
    if a.isEmpty { return here }; if h.isEmpty { return account }
    let needle = Array(a.utf8), bytes = Array(here.utf8)
    if needle.count <= bytes.count && (0...(bytes.count - needle.count)).contains(where: { bytes[$0..<($0 + needle.count)].elementsEqual(needle) }) { return here }
    return trim(account, leading: false) + "\n\n" + trim(here, leading: true)
  }

  static func trim(_ text: String, leading: Bool) -> String {
    let whitespace = TextWhitespace.contains
    var scalars = Array(text.unicodeScalars)
    if leading { scalars = Array(scalars.drop(while: whitespace)) }
    else { while let last = scalars.last, whitespace(last) { scalars.removeLast() } }
    return String(String.UnicodeScalarView(scalars))
  }
}
