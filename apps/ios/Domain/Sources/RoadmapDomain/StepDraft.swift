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
    // had, which with its address is all that tells one shared link from another; none of a new line.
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

    // Where the shared link the line renames stands among the step's; none where it is gone, or the line renames none.
    public func place(in links: [Step.Link]) -> Int? {
      guard kind == .shared, let renames else { return nil }
      return links.firstIndex(of: Step.Link(url: renames, label: was))
    }

    // The step's shared links with the line of one written among them: a new one last, or the one it renames in its place.
    func placed(in links: [Step.Link]) -> [Step.Link] {
      var placed = links
      if let renames {
        if let place = place(in: links) { placed[place] = Step.Link(url: renames, label: TextSpec.trimmed(text)) }
      } else if let address = RoadmapRules.typedAddress(text) {
        placed.append(Step.Link(url: address, label: ""))
      }
      return placed
    }

    // The line once the step is read anew, its subtasks and private links by their ids. What the line renames may have gone:
    // a subtask typed on is a new one, and a link takes its title with it. A shared link another device titled anew, the
    // only one of its address, is renamed from that title.
    func following(_ now: Held, from before: Held, items: Set<String>) -> Line? {
      guard let renames else { return self }
      switch kind {
      case .subtask where !items.contains(renames): return isUntouched ? nil : Line(.subtask, text: text, renames: nil, was: "")
      case .link where !items.contains(renames): return nil
      case .subtask, .link: return self
      case .shared:
        guard place(in: now.fields.links) == nil else { return self }
        let titled = now.fields.links.filter { $0.url == renames }
        guard titled.count == 1, before.fields.links.count(where: { $0.url == renames }) == 1 else { return nil }
        return Line(.shared, text: isUntouched ? titled[0].label : text, renames: renames, was: titled[0].label)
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
  // they typed stays theirs, to be written over it, and a note keeps the text they typed over, which its save merges by,
  // unless the step already holds what they typed.
  // `items` are the ids of the person's own subtasks and links of the step.
  public mutating func follow(_ now: Held, items: Set<String>) {
    var followed = standing(over: now)
    if held.note != base.note, held.note != now.note { followed.base.note = base.note }
    followed.line = line?.following(now, from: base, items: items)
    self = followed
  }

  // The draft once `now` of it is written: the step holds that, and the words the person has yet to confirm stand over it.
  func standing(over now: Held) -> StepDraft {
    var rest = StepDraft(of: step, holding: now)
    rest.hold(typedIn: self)
    rest.line = line
    return rest
  }

  // The draft with another of its step: a text only one of them changed is that one's, and one both changed holds the words
  // of both.
  func adding(_ other: StepDraft) -> StepDraft {
    var joined = self
    let texts: [WritableKeyPath<Held, String>] = [\.fields.label, \.fields.description, \.note]
    for text in texts where other.held[keyPath: text] != other.base[keyPath: text] {
      guard held[keyPath: text] != base[keyPath: text] else {
        joined.base[keyPath: text] = other.base[keyPath: text]
        joined.held[keyPath: text] = other.held[keyPath: text]
        continue
      }
      joined.held[keyPath: text] = RoadmapEntry.joinedWords(held[keyPath: text], other.held[keyPath: text])
    }

    guard let typed = other.line, !typed.isUntouched else { return joined }
    guard let line, !line.isUntouched else {
      joined.line = typed
      return joined
    }
    joined.line?.text = RoadmapEntry.joinedWords(line.text, typed.text)
    return joined
  }

  // The words typed in `draft` stand in place of the ones here, and what it leaves as its step has it stays.
  mutating func hold(typedIn draft: StepDraft) {
    if draft.held.fields.label != draft.base.fields.label { held.fields.label = draft.held.fields.label }
    if draft.held.fields.description != draft.base.fields.description { held.fields.description = draft.held.fields.description }
    if draft.held.note != draft.base.note { held.note = draft.held.note }
  }

  // A standing step's draft begun while the one the device kept of it could not be read, once it is: the kept words follow
  // the step as this draft last read it, and what was typed here stands in their place, a note with the text it was typed
  // over. `items` are the ids of the person's own subtasks and links of the step.
  public func joining(_ kept: StepDraft, items: Set<String>) -> StepDraft {
    var joined = kept
    joined.follow(base, items: items)
    joined.hold(typedIn: self)
    if held.note != base.note { joined.base.note = base.note }
    if let line, !line.isUntouched || joined.line == nil { joined.line = line }
    return joined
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

  // The list the line stands in was left. New Step takes an address as its link and lets go of what is none. On a step that
  // stands the words stay under its check, and only a line with nothing written on it goes.
  public mutating func leaveLine() {
    if isNew { takeLine() }
    if isNew || line?.isUntouched == true { line = nil }
  }

  // Why the draft can be written no more where it was typed: its roadmap went on another device, alone or with the step
  // that owned it, or its step did. None while both stand, and none while the device has yet to read the roadmap's steps.
  // Only an account that reads the whole of the person's list says what went (`StepDrafts.lost`).
  func lost(in tree: ID<RoadmapEntry>, of account: RoadmapAccount) -> CannotLand.Reason? {
    switch account.location(of: tree.description).standing {
    case .unknown, .hidden: return .roadmapDeleted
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

  // Where the step lands once the draft is written, as the domain reads it over the draft's two sides: its group, and the
  // steps it requires that are not done, in the order chosen. The roadmap it opens is the draft's where the draft changes
  // it, which the person's account reads as it would the pointer.
  public func lands(over graph: FollowGraph, in account: RoadmapAccount) -> EffectsRead.Lands? {
    let opened: EffectsRead.Links.Roadmap = held.roadmap == base.roadmap ? .asStored : held.roadmap.map { .opens($0) } ?? .none
    let links = EffectsRead.Links(requires: held.fields.requires, opens: held.fields.opens, roadmap: opened)
    return EffectsRead(graph, ids: [step.description], links: links, account: account).lands
  }
}

// MARK: - What the person does with a draft, and what it writes

extension StepDraft {
  // What a person does with a draft that writes some of it: the check over the keyboard, or Create, which take it whole;
  // the note alone, once its delete is answered; the line being written, by Return; the name, by the check of Details; and
  // a choice made there.
  public enum Act {
    case confirm, note, line, name
    case kind(String)
    case steps([String], StepDraftFields.Side)
    case dropLink(Step.Link)
  }

  // One write of an act, and the draft left once it lands, none once Create has made its step. The note goes by the kit's
  // own save; any other part of the step is one gesture of the domain's acts, `of` telling what is written over what.
  public struct Taken {
    public enum Write {
      case note(Draft<StepNote>)
      case acts([AnyActAction<RoadmapRefusal>], of: StepDraft)
    }

    // None where New Step's draft takes a choice, or the step holds the part already.
    public let write: Write?
    public let left: StepDraft?
  }

  // What an act comes to, its writes in their order: one that is refused or fails leaves the draft as the write before it
  // did. Everything typed stays the person's until the check, so any other act writes its own part over what the step holds
  // and leaves the rest unconfirmed. None where the draft cannot take the act: its words are not ones the roadmap takes, or
  // its step no longer `stands`, which the check alone brings back.
  public func taking(_ act: Act, stands: Bool, in tree: ID<RoadmapEntry>) -> [Taken]? {
    switch act {
    case .confirm:
      guard isReady else { return nil }
      guard stands else {
        // The step comes back before its note is written, which alone would lie under a step nobody sees.
        let rest = restTaken(in: tree)
        return [rest, rest.left?.noteTaken(in: tree)].compactMap { $0 }
      }
      let note = noteTaken(in: tree)
      let rest = (note?.left ?? self).restTaken(in: tree)
      return [note, rest].compactMap { $0 }
    case .note:
      guard stands else { return nil }
      return noteTaken(in: tree).map { [$0] } ?? []
    case .line:
      guard let line, !line.isUntouched, line.isReady else { return nil }
      var next = self
      next.line = line.renames == nil ? Line(line.kind == .shared ? .shared : .subtask) : nil
      guard line.kind == .shared else { return next.part(line, stands: stands, in: tree) { _ in } }
      return next.part(stands: stands, in: tree) { $0.fields.links = line.placed(in: $0.fields.links) }
    case .name:
      var named = self
      named.held = held.named
      let name = named.held.fields.label
      guard !name.isEmpty else { return nil }
      return named.part(stands: stands, in: tree) { $0.fields.label = name }
    case .kind(let hue):
      return part(stands: stands, in: tree) { $0.fields.color = hue }
    case .steps(let chosen, .requires):
      return part(stands: stands, in: tree) { $0.fields.requires = chosen }
    case .steps(let chosen, .opens):
      return part(stands: stands, in: tree) { $0.fields.opens = chosen }
    case .dropLink(let link):
      return part(stands: stands, in: tree) { held in
        if let place = held.fields.links.firstIndex(of: link) { held.fields.links.remove(at: place) }
      }
    }
  }

  // The note alone, as the kit's draft of it opened on the text the person typed over, which its save merges by; none where
  // the draft leaves the note as it stands.
  func noteTaken(in tree: ID<RoadmapEntry>) -> Taken? {
    guard held.note != base.note else { return nil }
    let read = StepNote(id: ID(step.record), text: base.note)
    var note = base.note.isEmpty ? Draft(new: read, in: tree.overlay) : Draft(opening: read, in: tree.overlay)
    note.current.text = held.note

    var now = base
    now.note = held.note
    return Taken(write: .note(note), left: standing(over: now))
  }

  // Everything but the note, which the draft left holds as the person typed it; a new step's draft ends with it.
  func restTaken(in tree: ID<RoadmapEntry>) -> Taken {
    var whole = self
    whole.takeLine()
    guard !isNew else { return Taken(write: .acts(whole.acts(in: tree), of: whole), left: nil) }

    var now = whole.held
    now.note = base.note
    var left = StepDraft(of: step, holding: now)
    left.held.note = held.note
    return Taken(write: .acts(whole.acts(in: tree, leaving: left), of: whole), left: left)
  }

  // One part of the step alone, a line of the person's own or a change of what the step holds. New Step's draft takes it.
  func part(_ line: Line? = nil, stands: Bool, in tree: ID<RoadmapEntry>, _ change: (inout Held) -> Void) -> [Taken]? {
    guard !isNew else {
      var left = self
      change(&left.held)
      return [Taken(write: nil, left: left)]
    }
    guard stands else { return nil }

    var alone = StepDraft(of: step, holding: base)
    change(&alone.held)
    alone.line = line
    let left = standing(over: alone.held)
    return [Taken(write: alone.isChanged ? .acts(alone.acts(in: tree, leaving: left), of: alone) : nil, left: left)]
  }

  // A line among the step's shared links is one of them, which the step's fields hold.
  mutating func takeLine() {
    guard let line, line.kind == .shared, line.isReady else { return }
    held.fields.links = line.placed(in: held.fields.links)
    self.line = nil
  }

  // Everything a draft holds but its note, as the acts of the domain it is, each reading what the ones before it wrote. A
  // new step is created after the first step it requires, linked from each, then leads to each step it opens, and last opens
  // the roadmap chosen. A standing step is changed in the fields that differ, its shared links written whole; the steps it
  // opens no more let go of it; it takes and drops what it requires; and it leads to the steps it newly opens, so the domain
  // reads every loop over the links as they will stand. A subtask or a link of the person's own comes last. With them the
  // device keeps `left` in place of the draft.
  func acts(in tree: ID<RoadmapEntry>, leaving left: StepDraft? = nil) -> [AnyActAction<RoadmapRefusal>] {
    let step = step
    let now = held.named
    let steps = { (held: [String]) -> [ID<RoadmapStep>] in held.map { ID(RecordID($0)) } }
    let leads = { (follower: ID<RoadmapStep>) -> AnyActAction<RoadmapRefusal> in
      AnyActAction(ChangePrerequisites(tree: tree, step: follower, add: [step]))
    }
    let kept: [AnyActAction<RoadmapRefusal>] = [AnyActAction(KeepStepDraft(left, of: step, in: tree))]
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

  // Every draft the device holds, with the roadmap of its step.
  static func all(in list: Reader) throws -> [(tree: ID<RoadmapEntry>, draft: StepDraft)] {
    try list.devices(prefix: keyPrefix).members.flatMap { (key: String, row: JSON) -> [(tree: ID<RoadmapEntry>, draft: StepDraft)] in
      StepDrafts(row: row).drafts.map { (ID(RecordID(String(key.dropFirst(keyPrefix.count)))), $0) }
    }
  }

  // The drafts that can be written no more where they were typed, each with why. A roadmap the device has yet to bring or
  // to read looks like one that went, so none is lost until the person's list has come whole, and then none of a roadmap
  // the list holds and the account does not know yet.
  public static func lost(of account: RoadmapAccount, in list: Reader) throws -> [(tree: ID<RoadmapEntry>, draft: StepDraft, reason: CannotLand.Reason)] {
    guard try list.isAnonymous || list.firstPullComplete() else { return [] }
    let roadmaps = list.repository(RoadmapEntry.self)
    return try all(in: list).compactMap { tree, draft in
      if account.location(of: tree.description).standing == .unknown, try roadmaps.find(tree, in: .drawn) != nil { return nil }
      return draft.lost(in: tree, of: account).map { (tree, draft, $0) }
    }
  }

  // The drafts a delete takes with it: a step's own, or where it names none those of every step of the roadmap, and those of
  // the steps of every roadmap under it.
  public static func going(with step: ID<RoadmapStep>? = nil, of tree: ID<RoadmapEntry>, in account: RoadmapAccount, from list: Reader) throws -> [StepDraft] {
    try all(in: list).filter { (each: (tree: ID<RoadmapEntry>, draft: StepDraft)) -> Bool in
      guard each.tree != tree else { return step == nil || each.draft.step == step }
      let way = account.location(of: each.tree.description).place?.path ?? []
      return way.contains { down in
        down.tree.utf8.elementsEqual(tree.description.utf8) && (step.map { down.step.utf8.elementsEqual($0.description.utf8) } ?? true)
      }
    }.map(\.draft)
  }

  public func draft(of step: ID<RoadmapStep>) -> StepDraft? { drafts.first { $0.step == step } }

  // The draft New Step opens on, the first where one begun before the row could be read is kept beside another.
  public var new: StepDraft? { drafts.first(where: \.isNew) }

  // The drafts with `draft` in the place of its step's, or with none of that step.
  func replacing(_ draft: StepDraft?, of step: ID<RoadmapStep>) -> StepDrafts {
    var kept = self
    kept.drafts.removeAll { $0.step == step }
    if let draft { kept.drafts.append(draft) }
    return kept
  }

  // The drafts with those of `others`, two of one step as one.
  func joining(_ others: StepDrafts) -> StepDrafts {
    others.drafts.reduce(self) { joined, other in
      joined.replacing(joined.draft(of: other.step)?.adding(other) ?? other, of: other.step)
    }
  }

  // The row's value; none where no draft is left.
  var json: JSON? {
    drafts.isEmpty ? nil : .object(JSON.Object(uniqueKeysWithValues: drafts.map { ($0.step.description, $0.json) }))
  }
}

// The device keeps a step's draft in its row of the roadmap, in place of the one it held, while the draft holds something to
// write, or lets it go. The row is the device's, not the roadmap's, so the act writes it through the account's scope, which a
// roadmap's end leaves writable.
public struct KeepStepDraft: ActAction {
  public let draft: StepDraft?
  public let step: ID<RoadmapStep>
  public let tree: ID<RoadmapEntry>

  public init(_ draft: StepDraft?, of step: ID<RoadmapStep>, in tree: ID<RoadmapEntry>) {
    self.draft = draft?.isChanged == true ? draft : nil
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
