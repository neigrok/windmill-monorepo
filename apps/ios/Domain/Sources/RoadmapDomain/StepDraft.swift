import DomainKit
import SyncAPI
import SyncCore

// What a person sets of a step and has not confirmed (Roadmap · iOS S.9 to S.14): the words they edit where these stand on
// the step's page, and everything New Step holds before Create. A draft knows its step, what the step held as the draft
// last read it, and what the person has made of it. The device keeps the drafts of a roadmap's steps in one row
// (`StepDrafts`) until the person confirms each or lets it go, so a call or a closed app loses none of their words.
public struct StepDraft: Equatable, Sendable {
  // The line being written under a step: a new subtask or link at its list's end, or a standing one renamed in its place.
  public struct Line: Equatable, Sendable {
    // The person's own subtask and link, and a link the step shares.
    public enum Kind: String, Sendable {
      case subtask, link, shared
    }

    public var kind: Kind
    public var text: String
    // What the line renames, the subtask's or the link's id or the address of a link the step shares, and the name it
    // had; none of a new line.
    public let renames: String?
    public let was: String

    public init(_ kind: Kind) {
      self.init(kind, text: "", renames: nil, was: "")
    }

    public init(renaming item: String, _ kind: Kind, called name: String) {
      self.init(kind, text: name, renames: item, was: name)
    }

    init(_ kind: Kind, text: String, renames: String?, was: String) {
      self.kind = kind
      self.text = text
      self.renames = renames
      self.was = was
    }

    // What the line's text is held to: a subtask's words, a new link's address, or a standing link's title.
    public var spec: TextSpec {
      switch (kind, renames) {
      case (.subtask, _): RoadmapSpecs.subtask
      case (.link, nil): RoadmapSpecs.url
      case (.link, _): RoadmapSpecs.linkTitle
      case (.shared, nil): RoadmapSpecs.linkUrl
      case (.shared, _): RoadmapSpecs.linkLabel
      }
    }

    // Whether the line would write nothing: a new one with no words on it, or a name left as it was.
    public var isUntouched: Bool { renames == nil ? TextSpec.isBlank(text) : text == was }

    // Whether the roadmap takes the line: a subtask with words, a new link with an address, a standing link by any title.
    public var isReady: Bool {
      switch (kind, renames) {
      case (.subtask, _): !TextSpec.isBlank(text)
      case (.link, nil), (.shared, nil): RoadmapRules.typedAddress(text) != nil
      case (.link, _), (.shared, _): true
      }
    }

    // Whether a text is a web address and nothing else, as one arrives from the clipboard: with its scheme, and no blank
    // within it.
    public static func isAddress(_ typed: String) -> Bool {
      let address = TextSpec.trimmed(typed)
      return address.contains("://") && !address.contains(where: \.isWhitespace) && RoadmapRules.typedAddress(address) != nil
    }
  }

  // What a step holds of what a draft sets: its fields; the roadmap it opens, none for an ordinary step and none for one
  // that owns a subtree, which no draft changes; and its note.
  public struct Held: Equatable, Sendable {
    public var fields: StepDraftFields
    public var roadmap: String?
    public var note: String

    public init(fields: StepDraftFields, roadmap: String? = nil, note: String = "") {
      self.fields = fields
      self.roadmap = roadmap
      self.note = note
    }
  }

  // A new step starts on Sky, as the web's does (`DEFAULT_DRAFT_COLOR`).
  public static let newKind = "sky"

  public let step: ID<RoadmapStep>
  // A step Create makes, which takes its id as its draft opens.
  public let isNew: Bool
  public private(set) var base: Held
  public var held: Held
  public var line: Line?

  // A new step's draft, which requires the step it follows where Add Next Step asked for it.
  public init(new step: ID<RoadmapStep>, after followed: String? = nil) {
    let blank = Held(fields: StepDraftFields(color: Self.newKind, requires: followed.map { [$0] } ?? []))
    self.init(step: step, isNew: true, base: blank, held: blank, line: nil)
  }

  // A step's draft, which holds the step as it stands.
  public init(of step: ID<RoadmapStep>, holding now: Held) {
    let standing = now.named
    self.init(step: step, isNew: false, base: standing, held: standing, line: nil)
  }

  init(step: ID<RoadmapStep>, isNew: Bool, base: Held, held: Held, line: Line?) {
    self.step = step
    self.isNew = isNew
    self.base = base
    self.held = held
    self.line = line
  }

  // Whether the draft holds anything a save would write.
  public var isChanged: Bool { held.named != base || line?.isUntouched == false }

  // Whether the draft can be written: the step has a name, and the line being written is one the roadmap takes.
  public var isReady: Bool {
    !held.named.fields.label.isEmpty && (line.map { $0.isUntouched || $0.isReady } ?? true)
  }

  // Whether letting the draft go asks first: a description or a note goes with it, words that stand nowhere else.
  public var asksBeforeGoing: Bool {
    isNew ? !TextSpec.isBlank(held.fields.description) : held.fields.description != base.fields.description || held.note != base.note
  }

  // Whether saving the draft deletes the note, by leaving no word of it, which asks first (S.16).
  public var deletesNote: Bool { TextSpec.isBlank(held.note) && !TextSpec.isBlank(base.note) }

  // The step read anew, changed here or by another device. What the person left alone follows it; a name or a description
  // they typed stays theirs, to be written over it, and a note keeps the text they typed over, which its save merges by. A
  // line that renames one of the `items` the step no longer holds writes a subtask's words as a new one, and lets a link's
  // title go.
  public mutating func follow(_ now: Held, items: Set<String>) {
    var followed = standing(over: now)
    if held.note != base.note { followed.base.note = base.note }
    self = followed
    guard let line, let renamed = line.renames, !items.contains(renamed) else { return }
    self.line = line.kind == .subtask ? Line(.subtask, text: line.text, renames: nil, was: "") : nil
  }

  // The draft once `now` of it is written: the step holds that, and the words the person has yet to confirm stand over it.
  public func standing(over now: Held) -> StepDraft {
    var rest = StepDraft(of: step, holding: now)
    if held.fields.label != base.fields.label { rest.held.fields.label = held.fields.label }
    if held.fields.description != base.fields.description { rest.held.fields.description = held.fields.description }
    if held.note != base.note { rest.held.note = held.note }
    rest.line = line
    return rest
  }

  // The step went on another device. The draft names it again as it is written, which brings the step back with the words.
  public mutating func followDeletion() {
    base.fields.label = ""
  }

  // A new step's roadmap read anew: a step it was placed by that has gone leaves the draft.
  public mutating func follow(_ tree: RoadmapTree) {
    held.fields.requires.removeAll { tree.step($0)?.present != true }
    held.fields.opens.removeAll { tree.step($0)?.present != true }
  }

  // Why the draft can be written no more where it was typed: its roadmap or its step went on another device. None while
  // both stand, and none while the device has yet to read what became of them.
  public func lost(in tree: ID<RoadmapEntry>, of account: RoadmapAccount) -> CannotLand.Reason? {
    switch account.location(of: tree.description).standing {
    case .unknown: return .roadmapDeleted
    case .hidden: return nil
    case .standing:
      guard !isNew, let read = account.standingTree(tree.description) else { return nil }
      return read.step(step.description)?.present == true ? nil : .stepDeleted
    }
  }

  // Every word the person typed that stands nowhere else, in reading order.
  public var words: [String] {
    let typed = [held.fields.label == base.fields.label ? "" : held.fields.label,
                 held.fields.description == base.fields.description ? "" : held.fields.description,
                 held.note == base.note ? "" : held.note,
                 line?.isUntouched == false ? line?.text ?? "" : ""]
    let links = held.fields.links.filter { !base.fields.links.contains($0) }.flatMap { [$0.label, $0.url] }
    return (typed + links).map(TextSpec.trimmed).filter { !$0.isEmpty }
  }

  // The note as the kit's draft of it, opened on the text the person typed over and saved by its own one save; none where
  // the draft leaves the note as it stands.
  public func note(in tree: ID<RoadmapEntry>) -> Draft<StepNote>? {
    guard held.note != base.note else { return nil }
    let standing = StepNote(id: ID(step.record), text: base.note)
    var note = base.note.isEmpty ? Draft(new: standing, in: tree.overlay) : Draft(opening: standing, in: tree.overlay)
    note.current.text = held.note
    return note
  }

  // Where the step lands once the draft is written, as the domain reads it over the draft's two sides: its group, and the
  // steps it requires that are not done, in the order chosen. The roadmap it opens is the draft's where the draft changes
  // it, which the person's account reads as it would the pointer.
  public func lands(over graph: FollowGraph, in account: RoadmapAccount) -> EffectsRead.Lands? {
    let opened: EffectsRead.Links.Roadmap = held.roadmap == base.roadmap ? .asStored : held.roadmap.map { .opens($0) } ?? .none
    let links = EffectsRead.Links(requires: held.fields.requires, opens: held.fields.opens, roadmap: opened)
    return EffectsRead(graph, ids: [step.description], links: links, account: account).lands
  }

  // The draft's one write of all but its note, as the acts of the domain it is, each reading what the ones before it wrote.
  // A new step is created after the first step it requires, linked from each, then leads to each step it opens, and last
  // opens the roadmap chosen. A standing step is changed in the fields that differ, its shared links written whole; the
  // steps it opens no more let go of it; it takes and drops what it requires; it leads to the steps it newly opens, so the
  // domain reads every loop over the links as they will stand; and it opens another roadmap, or none. A subtask or a link
  // of the person's own comes last. With them the device keeps `rest` in place of the draft, none where nothing is left.
  public func acts(in tree: ID<RoadmapEntry>, leaving rest: StepDraft? = nil) -> [AnyActAction<RoadmapRefusal>] {
    let step = step
    let now = written
    let steps = { (held: [String]) -> [ID<RoadmapStep>] in held.map { ID(RecordID($0)) } }
    let leads = { (follower: ID<RoadmapStep>) -> AnyActAction<RoadmapRefusal> in
      AnyActAction(ChangePrerequisites(tree: tree, step: follower, add: [step]))
    }
    let kept: [AnyActAction<RoadmapRefusal>] = [AnyActAction(KeepStepDraft(rest, of: step, in: tree))]
    guard !isNew else {
      let made = RoadmapStep.Changes(label: now.fields.label, color: now.fields.color, description: now.fields.description,
                                     links: now.fields.links.isEmpty ? nil : now.fields.links)
      let create: [AnyActAction<RoadmapRefusal>] = [AnyActAction(CreateStep(tree: tree, step: made, prerequisites: steps(now.fields.requires), id: step))]
      let opens = now.roadmap.map { [AnyActAction<RoadmapRefusal>(PointStep.set(tree: tree, step: step, opens: ID(RecordID($0))))] } ?? []
      return create + steps(now.fields.opens).map(leads) + opens + kept
    }

    var acts: [AnyActAction<RoadmapRefusal>] = []
    let changes = RoadmapStep.Changes(label: now.fields.label == base.fields.label ? nil : now.fields.label,
                                      color: now.fields.color == base.fields.color ? nil : now.fields.color,
                                      description: now.fields.description == base.fields.description ? nil : now.fields.description,
                                      links: now.fields.links == base.fields.links ? nil : now.fields.links)
    if changes.label != nil || changes.color != nil || changes.description != nil || changes.links != nil {
      acts.append(AnyActAction(ChangeStep(tree: tree, step: step, changes: changes)))
    }
    for follower in steps(base.fields.opens.filter { !now.fields.opens.contains($0) }) {
      acts.append(AnyActAction(ChangePrerequisites(tree: tree, step: follower, remove: [step])))
    }
    let taken = steps(now.fields.requires.filter { !base.fields.requires.contains($0) })
    let dropped = steps(base.fields.requires.filter { !now.fields.requires.contains($0) })
    if !taken.isEmpty || !dropped.isEmpty { acts.append(AnyActAction(ChangePrerequisites(tree: tree, step: step, add: taken, remove: dropped))) }
    acts += steps(now.fields.opens.filter { !base.fields.opens.contains($0) }).map(leads)
    if now.roadmap != base.roadmap {
      acts.append(AnyActAction(now.roadmap.map { PointStep.set(tree: tree, step: step, opens: ID(RecordID($0))) } ?? PointStep.clear(tree: tree, step: step)))
    }
    if let line, !line.isUntouched, line.isReady {
      let named = TextSpec.trimmed(line.text)
      switch (line.kind, line.renames) {
      case (.subtask, nil): acts.append(AnyActAction(AddSubtask(tree: tree, step: step, item: Subtask.Changes(label: named))))
      case (.subtask, let item?): acts.append(AnyActAction(ChangeSubtask(tree: tree, id: ID(RecordID(item)), changes: Subtask.Changes(label: named))))
      case (.link, nil): acts.append(AnyActAction(AddStepLink(tree: tree, step: step, item: WorkspaceLink.Changes(url: RoadmapRules.typedAddress(named), title: ""))))
      case (.link, let item?): acts.append(AnyActAction(ChangeStepLink(tree: tree, id: ID(RecordID(item)), changes: WorkspaceLink.Changes(title: named))))
      case (.shared, _): break
      }
    }
    return acts + kept
  }

  // What the draft writes of the step: its name without the blanks around it, and its shared links with the line of one
  // among them, the new link last.
  var written: Held {
    var written = held.named
    guard let line, line.kind == .shared, line.isReady else { return written }
    guard let renamed = line.renames else {
      if let address = RoadmapRules.typedAddress(line.text) { written.fields.links.append(Step.Link(url: address, label: "")) }
      return written
    }
    guard let place = written.fields.links.firstIndex(where: { $0.url.utf8.elementsEqual(renamed.utf8) }) else { return written }
    written.fields.links[place] = Step.Link(url: renamed, label: TextSpec.trimmed(line.text))
    return written
  }

  // The line written into the draft itself, where the draft is what holds it: a new step's shared link joins its links.
  public mutating func takeLine() {
    held = written
    line = nil
  }
}

extension StepDraft.Held {
  // The step by its name without the blanks around it, as it is written.
  var named: Self {
    var named = self
    named.fields.label = TextSpec.trimmed(fields.label)
    return named
  }
}

// The drafts of one roadmap's steps as the device's row of the roadmap holds them, one of a step at most: the row's object
// holds each by its step's id. A draft another version of the app left in a form this one cannot read is none.
public struct StepDrafts: Sendable {
  static let keyPrefix = "stepDrafts:"
  static func key(of tree: ID<RoadmapEntry>) -> String { "\(keyPrefix)\(tree)" }

  public private(set) var drafts: [StepDraft]

  init(row: JSON?) {
    guard case .object(let held)? = row else {
      drafts = []
      return
    }
    drafts = held.members.compactMap { try? StepDraft(of: ID(RecordID($0.key)), json: $0.value) }
  }

  public init(of tree: ID<RoadmapEntry>, in account: Reader) throws {
    self.init(row: try account.device(Self.key(of: tree)))
  }

  // Every roadmap's drafts the device holds, by the roadmap.
  public static func all(in account: Reader) throws -> [(tree: ID<RoadmapEntry>, drafts: [StepDraft])] {
    try account.devices(prefix: keyPrefix).members.map { (ID(RecordID(String($0.key.dropFirst(keyPrefix.count)))), StepDrafts(row: $0.value).drafts) }
  }

  public func draft(of step: ID<RoadmapStep>) -> StepDraft? { drafts.first { $0.step == step } }

  // The one draft New Step holds.
  public var new: StepDraft? { drafts.first(where: \.isNew) }

  // The drafts with `draft` in the place of its step's, or with none of that step.
  func replacing(_ draft: StepDraft?, of step: ID<RoadmapStep>) -> StepDrafts {
    var kept = self
    kept.drafts.removeAll { $0.step == step }
    if let draft { kept.drafts.append(draft) }
    return kept
  }

  // The drafts with those of `others` whose step has none here.
  func joining(_ others: StepDrafts) -> StepDrafts {
    var joined = self
    joined.drafts += others.drafts.filter { draft(of: $0.step) == nil }
    return joined
  }

  // The row's value; none where no draft is left.
  var json: JSON? {
    drafts.isEmpty ? nil : .object(JSON.Object(uniqueKeysWithValues: drafts.map { ($0.step.description, $0.json) }))
  }
}

// The device keeps a step's draft in its row of the roadmap, in place of the one it held, or lets it go. The row is the
// device's, not the roadmap's, so the act writes it through the account's scope, which a roadmap's end leaves writable.
public struct KeepStepDraft: ActAction {
  public let draft: StepDraft?
  public let step: ID<RoadmapStep>
  public let tree: ID<RoadmapEntry>

  public init(_ draft: StepDraft?, of step: ID<RoadmapStep>, in tree: ID<RoadmapEntry>) {
    self.draft = draft
    self.step = step
    self.tree = tree
  }

  public func load(_ read: ActReader) throws -> StepDrafts {
    try read.inScope(RoadmapEntry.scope) { (account: Reader) throws -> StepDrafts in try StepDrafts(of: tree, in: account) }
  }

  public func decide(_ kept: StepDrafts, ids: ActIDSource) -> ActDecision<Void, RoadmapRefusal> {
    guard kept.draft(of: step) != draft else { return .unchanged(()) }
    var plan = Plan()
    plan.device(StepDrafts.key(of: tree), kept.replacing(draft, of: step).json)
    return .write(plan, in: RoadmapEntry.scope, ())
  }
}

// MARK: - A draft in its row

extension StepDraft {
  init(of step: ID<RoadmapStep>, json: JSON) throws {
    self.init(step: step, isNew: try json.member("isNew").asBool(), base: try Held(json: json.member("base")), held: try Held(json: json.member("held")),
              line: try json["line"].map { try Line(json: $0) })
  }

  var json: JSON {
    var row: JSON.Object = ["isNew": .bool(isNew), "base": base.json, "held": held.json]
    row["line"] = line?.json
    return .object(row)
  }
}

extension StepDraft.Held {
  init(json: JSON) throws {
    let links = try json.member("links").asArray().map { Step.Link(url: try $0.text("url"), label: try $0.text("label")) }
    let fields = StepDraftFields(label: try json.text("label"), description: try json.text("description"), color: try json.text("color"),
                                 requires: try json.texts(ifAny: "requires") ?? [], opens: try json.texts(ifAny: "opens") ?? [], links: links)
    self.init(fields: fields, roadmap: try json.text(ifAny: "roadmap"), note: try json.text("note"))
  }

  var json: JSON {
    var held: JSON.Object = ["label": .string(fields.label), "description": .string(fields.description), "color": .string(fields.color),
                             "requires": .array(fields.requires.map(JSON.string)), "opens": .array(fields.opens.map(JSON.string)),
                             "links": .array(fields.links.map(\.json)), "note": .string(note)]
    held["roadmap"] = roadmap.map(JSON.string)
    return .object(held)
  }
}

extension StepDraft.Line {
  init(json: JSON) throws {
    guard let kind = Kind(rawValue: try json.text("kind")) else { throw JSONError.shape("no line of a step is a \(json)") }
    self.init(kind, text: try json.text("text"), renames: try json.text(ifAny: "renames"), was: try json.text("was"))
  }

  var json: JSON {
    var line: JSON.Object = ["kind": .string(kind.rawValue), "text": .string(text), "was": .string(was)]
    line["renames"] = renames.map(JSON.string)
    return .object(line)
  }
}
