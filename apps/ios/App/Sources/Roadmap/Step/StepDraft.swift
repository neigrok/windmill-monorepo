import Foundation
import Observation
import DomainKit
import RoadmapDomain
import SyncAPI
import SyncCore

// The step form's draft (Roadmap · iOS 05.1 to 05.8, 07.6): what a person sets of a step before Create or Save writes
// it, as one gesture through the room's write door. A new step takes its id as the form opens; a draft of a step starts
// from what its page shows. What the form offers is read from the roadmap as the form last read it: the six kinds, the
// steps a list may take and the ones that would close a loop, and the group the step would land in. The draft itself is
// the domain's (`StepDraftFields`), with the loops its lists refuse, so the form and Coach's `draft_step` keep one set
// of rules; what a name, a description, a link between steps and a link the step shares may be is the domain's too, and
// so is every refusal of the save. In a new step's form Coach fills the draft too (05.9 to 05.12): a fill writes the
// fields it changed onto the draft as it stands, and its Undo puts back what they held just before; nothing is written
// until Create.
@Observable @MainActor
final class StepDraft: Identifiable {
  // A step's id as the domain's acts take it. The draft is itself identified, as the sheet it stands in asks, so inside
  // it `ID` alone names the draft's own identity and the kit's is written out.
  typealias StepID = DomainKit.ID<RoadmapStep>

  // The gesture that raised the form, as its events name it: the foot's +, New Step on a roadmap with no step or on a
  // Find that matched nothing, Edit on a step's page, or Edit in a Board row's long-press menu.
  enum Door: String {
    case foot, empty, find, page, menu
  }

  // The two sides a step is placed from, each a list of steps: the ones it requires, and the ones it opens.
  typealias Side = StepDraftFields.Side

  // What a footer of the form says in ink: a name typed and cleared, or a step that would close a loop in a list.
  enum Refusal: Equatable {
    case name
    case loop(StepID, Side)
  }

  // What the form sets of a step: what Create or Save writes of it, its name as typed, its lists in the order chosen (a new
  // step is placed after the first step it requires) and its links in the step's order; and the roadmap it opens, none for
  // an ordinary step, and none for one that owns a subtree, which no form changes.
  struct Fields: Equatable {
    var step: StepDraftFields
    var roadmap: String?
  }

  // A list's steps as it groups them: the ones chosen as it opened, every other step it may take, and the ones that
  // would close a loop.
  struct Choices {
    let selected: [RoadmapModel.Row]
    let all: [RoadmapModel.Row]
    let blocked: [RoadmapModel.Row]
  }

  // Coach's fill of the draft in one turn (05.9, 05.9b, 05.12): the sentence the person sent, Coach's message that answers it,
  // the fields Coach wrote, in the form's order, and the value each held just before Coach first wrote it.
  struct CoachFill {
    let sentence: String
    let message: DomainKit.ID<CoachMessage>
    var written: [DraftStep.Field] = []
    var before: StepDraftFields
  }

  // A new draft starts on Sky, as the web's does (`DEFAULT_DRAFT_COLOR`).
  static let newKind = "sky"

  unowned let room: RoadmapModel
  // The roadmap the draft writes to.
  let tree: DomainKit.ID<RoadmapEntry>
  let step: StepID
  let isNew: Bool
  let door: Door
  // The engine's binding the room read the roadmap under as the form opened, the only one the form stays under.
  let seat: ActiveBinding?
  // What the step held as the form opened; a new step's holds nothing a person set.
  let base: Fields
  // The roadmap the draft writes to, as the form last read it: the open one while it stands, and what it held once the
  // step or the roadmap is deleted, here or by another device, which a form holding the person's words keeps offering.
  private(set) var open: RoadmapModel.OpenRoadmap?
  private(set) var fields: Fields
  private(set) var refusal: Refusal?
  // The subtree the step owns, which the form names and changes nothing of.
  private(set) var subtree: RoadmapModel.Opened?
  // Discard draft? stands over Cancel.
  var asksDiscard = false
  // Coach's fill in the turn it fills the draft in now or last did; the fields of the draft that hold what Coach wrote, in
  // any turn, until a hand edit or an Undo takes them back; and Coach's message whose words stand over the form's composer
  // (05.11), until the next send or the first hand edit.
  private(set) var coachFill: CoachFill?
  private(set) var coachHolds: Set<DraftStep.Field> = []
  var answer: DomainKit.ID<CoachMessage>?

  // Whether Create writes a field Coach filled, as Create's event tells.
  var coached: Bool { !coachHolds.isEmpty }

  init(new step: StepID, of tree: DomainKit.ID<RoadmapEntry>, by door: Door, in room: RoadmapModel) {
    self.room = room
    self.tree = tree
    self.step = step
    self.door = door
    isNew = true
    seat = room.root.seat
    base = Fields(step: StepDraftFields(color: Self.newKind))
    fields = base
    open = standing
  }

  // A step's name is edited from its label without the blanks around it, so an untouched name writes nothing.
  init(editing page: RoadmapModel.OpenStep, of tree: DomainKit.ID<RoadmapEntry>, by door: Door, in room: RoadmapModel) {
    self.room = room
    self.tree = tree
    step = StepID(RecordID(page.row.id))
    self.door = door
    isNew = false
    seat = room.root.seat
    base = Fields(step: StepDraftFields(label: RoadmapModel.name(typed: page.row.step.label), description: page.row.step.description,
                                        color: page.row.step.color, requires: page.requires.map(\.id), opens: page.opens.map(\.id),
                                        links: page.row.step.links),
                  roadmap: page.row.opening.flatMap { $0.owned ? nil : $0.tree })
    subtree = page.row.opening.flatMap { $0.owned ? $0 : nil }
    fields = base
    open = standing
  }

  // The roadmap the draft writes to, while the room has it open and, for a draft of a step, still holds the step.
  var standing: RoadmapModel.OpenRoadmap? {
    guard case .open(let open) = room.phase, open.id == tree, isNew || open.step(step.description) != nil else { return nil }
    return open
  }

  // The room read the phone's copy anew (Roadmap on the sync engine §6). While the roadmap stands the form reads it as it
  // is now. Once the step or the roadmap is gone, a form holding the person's words stays on what it last read, so Save
  // brings a step deleted elsewhere back with them, and one holding none closes. Read under another binding, the account
  // changed, the form closes whatever it holds, so no draft is written to another account.
  func follow() {
    guard room.root.seat == seat else {
      room.draft = nil
      return
    }
    if let standing { open = standing }
    else if !isChanged { room.draft = nil }
  }

  // The name as it is written: without the blanks around it, as the web's editor takes one (`CreateStepRequest`,
  // `SaveFieldRequest`).
  var label: String { RoadmapModel.name(typed: fields.step.label) }

  // The draft keeps no more of a text than the domain takes. A name typed and then cleared is refused in its footer,
  // which leaves at the first character (05.6a): a step needs a name, as the web's editor rules (`StepDraft.validate`).
  var name: String {
    get { fields.step.label }
    set {
      let held = RoadmapSpecs.label.holding(newValue)
      guard held != fields.step.label else { return }
      let named = !label.isEmpty
      fields.step.label = held
      handEdited(.label)
      if named && label.isEmpty { refuse(.name) }
      if !label.isEmpty && refusal == .name { refusal = nil }
    }
  }

  var description: String {
    get { fields.step.description }
    set {
      let held = RoadmapSpecs.description.holding(newValue)
      guard held != fields.step.description else { return }
      fields.step.description = held
      handEdited(.description)
    }
  }

  var kind: String {
    get { fields.step.color }
    set {
      guard newValue != fields.step.color else { return }
      fields.step.color = newValue
      handEdited(.kind)
    }
  }

  // The Roadmap row's choice, from the attach list.
  var roadmap: String? {
    get { fields.roadmap }
    set { fields.roadmap = newValue }
  }

  // Whether the draft holds anything a save would write.
  var isChanged: Bool {
    let (now, was) = (fields.step, base.step)
    return label != was.label || now.description != was.description || now.color != was.color || Set(now.requires) != Set(was.requires)
      || Set(now.opens) != Set(was.opens) || now.links != was.links || fields.roadmap != base.roadmap
  }

  // The links the step shares, as the draft holds them: every one, whatever its address, so a save drops none.
  var links: [RoadmapDomain.Step.Link] { fields.step.links }

  // Add Link is offered while the step holds fewer links than the domain takes.
  var takesLink: Bool { fields.step.links.count < RoadmapSpecs.links.max }

  // Add, in the link form: the address with its title, without the blanks around it, joins the draft.
  func add(link address: LinkAddress, titled typed: String) {
    guard takesLink else { return }
    fields.step.links.append(RoadmapDomain.Step.Link(url: address.url.absoluteString, label: RoadmapModel.name(typed: typed)))
    handEdited(.links)
  }

  // A link's swipe in the form: it leaves the draft.
  func removeLink(at place: Int) {
    guard fields.step.links.indices.contains(place) else { return }
    fields.step.links.remove(at: place)
    handEdited(.links)
  }

  // Create is offered once the step has a name, and Save once a named step is changed; while Coach fills the draft, Create
  // waits for its turn to end (05.12).
  var commits: Bool { !label.isEmpty && (isNew || isChanged) && !drafting }

  // A turn asked from this form runs: a room turn running holds nothing of the form's.
  var drafting: Bool { room.coach.map { $0.form === self && $0.running?.drafting == true } ?? false }

  // The write's name in the room's events and reports: the web's word for the gesture.
  var write: String { isNew ? "CreateNode" : "EditNode" }

  // The six kinds, as the open roadmap's legend lists them for every step.
  var kinds: [RoadmapLegend.Choice] { open?.legend.choices ?? [] }

  // Where the step lands once written, as the domain reads it over the draft's sides (`EffectsRead.lands`), as the web's
  // editor does (`StepDraft.placement`): its group, and the steps it requires that are not done, in the order chosen. The
  // roadmap it opens is the draft's where the draft changes it, which the person's account reads as it would the pointer.
  var lands: EffectsRead.Lands? {
    guard let open else { return nil }
    let roadmap: EffectsRead.Links.Roadmap = fields.roadmap == base.roadmap ? .asStored : fields.roadmap.map { .opens($0) } ?? .none
    let links = EffectsRead.Links(requires: fields.step.requires, opens: fields.step.opens, roadmap: roadmap)
    return EffectsRead(open.graph, ids: [step.description], links: links, account: room.account).lands
  }

  // Whether the form says where the step will land: of a new step, and of a step only where the change would move it to
  // another group (05.8); never where it lands in Done, as the web's editor says nothing there.
  var moves: Bool {
    guard let lands, lands.column != .done else { return false }
    return isNew || open?.step(step.description)?.card.column != lands.column
  }

  // The steps a list holds checked, in the order chosen.
  func chosen(_ side: Side) -> [StepID] { fields.step.chosen(side).map { StepID(RecordID($0)) } }

  // The names of the steps a list holds checked, in the roadmap's order: what its row says on the form.
  func names(_ side: Side) -> [String] {
    guard let open else { return [] }
    let held = Set(chosen(side))
    return open.tree.index.ids.filter { held.contains(StepID(RecordID($0))) }.compactMap { open.step($0)?.name }
  }

  // Whether the roadmap holds another step for a list to offer: with none, Requires and Opens stand disabled.
  var offersSteps: Bool {
    open?.tree.index.ids.contains { !$0.utf8.elementsEqual(step.description.utf8) } ?? false
  }

  // The steps a link with the draft's step would close a loop through, over the roadmap as the draft would leave it: the
  // domain's read over the draft's sides (`StepDraftFields.blocked`), as the web's editor reads it (`blockedPrerequisites`),
  // which has no Opens.
  func blocked(_ side: Side) -> Set<StepID> {
    guard let open else { return [] }
    return Set(fields.step.blocked(side, of: step.description, over: open.graph).map { StepID(RecordID($0)) })
  }

  // A list as it groups its steps (05.3, 05.4): the ones chosen as it opened, which a search never hides; every other
  // step it may take, done first, then up next, then locked, each in the roadmap's order, as the web's picker lists
  // them; and the ones that would close a loop. A search keeps the steps whose name holds the words typed, in any case.
  func choices(of side: Side, chosenAtOpening: [StepID], finding query: String) -> Choices {
    guard let open else { return Choices(selected: [], all: [], blocked: []) }
    let others = open.tree.index.ids.filter { !$0.utf8.elementsEqual(step.description.utf8) }
      .compactMap { (other: String) -> RoadmapModel.Row? in open.step(other) }
    let ordered = [BoardRead.Column.Name.done, .upNext, .locked].flatMap { (column: BoardRead.Column.Name) -> [RoadmapModel.Row] in
      others.filter { $0.card.column == column }
    }
    let opened = Set(chosenAtOpening)
    let loops = blocked(side)
    let sought = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
    let found = { (row: RoadmapModel.Row) -> Bool in sought.isEmpty || row.name.lowercased().contains(sought) }
    let id = { (row: RoadmapModel.Row) -> StepID in StepID(RecordID(row.id)) }
    return Choices(selected: ordered.filter { opened.contains(id($0)) },
                   all: ordered.filter { !opened.contains(id($0)) && !loops.contains(id($0)) && found($0) },
                   blocked: ordered.filter { !opened.contains(id($0)) && loops.contains(id($0)) && found($0) })
  }

  // A tap on a step in a list takes it or drops it in place. A step that would close a loop is not taken, and its
  // group's footer names it (05.6b).
  func toggle(_ row: RoadmapModel.Row, in side: Side) {
    var held = fields.step.chosen(side)
    if let place = held.firstIndex(of: row.id) {
      held.remove(at: place)
    } else if blocked(side).contains(StepID(RecordID(row.id))) {
      refuse(.loop(StepID(RecordID(row.id)), side))
      return
    } else {
      held.append(row.id)
    }
    if case .loop = refusal { refusal = nil }
    if side == .requires { fields.step.requires = held } else { fields.step.opens = held }
    handEdited(side == .requires ? .requires : .opens)
  }

  // A list left takes the loop it refused with it: the form itself says only what a save was refused.
  func listClosed() {
    if case .loop = refusal { refusal = nil }
  }

  // The form's own refusal stands in its footer and is told by its kind, as a write the room refuses is.
  func refuse(_ refused: Refusal) {
    refusal = refused
    room.telemetry.event("roadmap_write_refused", properties: ["write": write, "refusal": refused == .name ? "noName" : "loop"])
  }

  // The draft's one save, as the acts of the domain it is, each reading what the ones before it wrote. A new step is
  // created after the first step it requires, linked from each, then leads to each step it opens, and last opens the
  // roadmap chosen. A step is changed in the fields that differ, as the web's edit is (`editGesture`), its shared links
  // written whole where one was added or removed; the steps it opens no more let go of it; it takes and drops what it
  // requires; it leads to the steps it newly opens, so the domain reads every loop over the links as they will stand; and
  // last it opens another roadmap, or none.
  var acts: [AnyActAction<RoadmapRefusal>] {
    let (tree, step, now, was) = (tree, step, fields.step, base.step)
    let ids = { (held: [String]) in held.map { StepID(RecordID($0)) } }
    let leads = { (follower: StepID) -> AnyActAction<RoadmapRefusal> in
      AnyActAction(ChangePrerequisites(tree: tree, step: follower, add: [step]))
    }
    if isNew {
      let made = RoadmapStep.Changes(label: label, color: now.color, description: now.description, links: now.links.isEmpty ? nil : now.links)
      let create: [AnyActAction<RoadmapRefusal>] = [AnyActAction(CreateStep(tree: tree, step: made, prerequisites: ids(now.requires), id: step))]
      let opens = fields.roadmap.map { [AnyActAction<RoadmapRefusal>(PointStep.set(tree: tree, step: step, opens: DomainKit.ID(RecordID($0))))] } ?? []
      return create + ids(now.opens).map(leads) + opens
    }
    var acts: [AnyActAction<RoadmapRefusal>] = []
    let changes = RoadmapStep.Changes(label: label == was.label ? nil : label, color: now.color == was.color ? nil : now.color,
                                      description: now.description == was.description ? nil : now.description,
                                      links: now.links == was.links ? nil : now.links)
    if changes.label != nil || changes.color != nil || changes.description != nil || changes.links != nil {
      acts.append(AnyActAction(ChangeStep(tree: tree, step: step, changes: changes)))
    }
    for follower in ids(was.opens) where !now.opens.contains(follower.description) {
      acts.append(AnyActAction(ChangePrerequisites(tree: tree, step: follower, remove: [step])))
    }
    let taken = ids(now.requires.filter { !was.requires.contains($0) })
    let dropped = ids(was.requires.filter { !now.requires.contains($0) })
    if !taken.isEmpty || !dropped.isEmpty { acts.append(AnyActAction(ChangePrerequisites(tree: tree, step: step, add: taken, remove: dropped))) }
    acts += ids(now.opens.filter { !was.opens.contains($0) }).map(leads)
    guard fields.roadmap != base.roadmap else { return acts }
    let pointer = fields.roadmap.map { PointStep.set(tree: tree, step: step, opens: DomainKit.ID(RecordID($0))) } ?? PointStep.clear(tree: tree, step: step)
    return acts + [AnyActAction(pointer)]
  }

  // Create or Save: the draft's one write. Written, the form closes and the band holds its Undo; a new step's group
  // opens on the Board, which shows the step washed, clearing what of its query hides it once the phone's copy holds
  // the step. A save of a step deleted elsewhere brings it back, as the band then says. A save the roadmap already holds
  // closes the form too. Refused, the form stays: a loop the domain found is named in the footer by the first step chosen
  // that closes one, and any other refusal is the door's to tell, a roadmap the phone holds deleted among them. A commit
  // that failed leaves the form as it was. Closed, a link that waited on the form is followed.
  func save() {
    guard commits, let open else { return }
    let lands = self.lands?.column ?? .upNext
    switch room.write(acts, as: write) {
    case .committed(_, let receipt):
      room.draft = nil
      if fields.roadmap != base.roadmap {
        let step = fields.roadmap == nil ? "detach" : base.roadmap == nil ? "attach" : "change"
        let target = fields.roadmap.map { ["target": room.target(of: $0)] } ?? [:]
        room.telemetry.event("roadmap_tree_attach", properties: target.merging(["step": step, "door": "form"]) { _, told in told })
      }
      if isNew {
        room.folded.remove(lands)
        room.reading.reveal(step.description)
        room.telemetry.event("roadmap_board_create", properties: ["step": "saved", "column": lands.rawValue, "coached": String(coached)])
        room.show(RoadmapModel.Band(.created(step: label, in: lands), of: receipt, act: .step("create"), arrived: [step.description]))
      } else {
        let (now, was) = (fields.step, base.step)
        room.telemetry.event("roadmap_board_edit", properties: [
          "step": "saved", "name": String(label != was.label), "description": String(now.description != was.description),
          "kind": String(now.color != was.color), "prerequisites": String(Set(now.requires) != Set(was.requires)),
          "opens": String(Set(now.opens) != Set(was.opens)), "links": String(now.links != was.links),
          "roadmap": String(fields.roadmap != base.roadmap),
        ])
        room.show(RoadmapModel.Band(.saved(step: label), of: receipt, act: .step("edit")))
      }
      room.root.links?.followPending(in: room.root)
    case .unchanged:
      room.draft = nil
      room.root.links?.followPending(in: room.root)
    case .refused(.invalid(let violation)) where violation.rule == RoadmapChecks.cycle:
      if let closing = fields.step.closing(of: step.description, over: open.graph) { refusal = .loop(StepID(RecordID(closing.step)), closing.side) }
    case .refused, .failed, .overtaken: break
    }
  }

  // MARK: - Coach's fill

  // The draft as a `draft_step` call reads it: the form's roadmap, the step Create makes, and what the form holds now.
  var drafted: DraftedStep { DraftedStep(treeId: tree.description, step: step.description, fields: fields.step) }

  // A sentence sent from the form's composer (05.12): Coach's turn fills the draft afresh, and the words of its last answer
  // leave the form.
  func asked(_ sentence: String, answeredBy message: DomainKit.ID<CoachMessage>) {
    coachFill = CoachFill(sentence: sentence, message: message, before: fields.step)
    answer = nil
  }

  // A call of the turn took (05.9, 05.12): only the fields it changed are written, onto the draft as it stands, so what the
  // person types elsewhere meanwhile stays; each keeps the value it held just before Coach first wrote it this turn.
  func fill(_ fill: DraftStep.Fill) {
    guard var held = coachFill else { return }
    for field in fill.filled {
      if !held.written.contains(field) {
        held.before.take(field, from: fields.step)
        held.written.append(field)
      }
      fields.step.take(field, from: fill.fields)
    }
    held.written = DraftStep.Field.allCases.filter(held.written.contains)
    coachFill = held
    coachHolds.formUnion(fill.filled)
    if !label.isEmpty && refusal == .name { refusal = nil }
  }

  // Undo of the fill (05.9b): each field Coach wrote goes back to its value just before, and the fill is over. What it took
  // back is answered, with the sentence that asked it; nothing where the draft holds no fill.
  func undoFill() -> CoachFill? {
    guard let held = coachFill, !held.written.isEmpty else { return nil }
    for field in held.written { fields.step.take(field, from: held.before) }
    coachHolds.subtract(held.written)
    coachFill = nil
    answer = nil
    return held
  }

  // A hand edit (05.10, 05.11): Coach's words leave the form, and an edit of a field Coach wrote makes that field the
  // person's own again: the band and its Undo go, and the field leaves the fill, so no Undo takes back what they typed. A
  // later call of the same turn still fills the draft, and its band comes back as the turn ends.
  func handEdited(_ field: DraftStep.Field) {
    answer = nil
    coachHolds.remove(field)
    guard let written = coachFill?.written, written.contains(field) else { return }
    coachFill?.written = written.filter { $0 != field }
    if room.band?.says == .draftUpdated {
      room.endBand()
      room.telemetry.event("roadmap_coach_draft", properties: ["step": "retired"])
    }
  }

  // Cancel, or the sheet sent away: a changed draft asks once, and an unchanged one closes with nothing written.
  func cancel() {
    guard !isChanged else {
      asksDiscard = true
      return
    }
    close(told: "cancel")
  }

  // Discard, the question's one answer: the draft goes with nothing written.
  func discard() {
    close(told: "discard")
  }

  // The form closes unwritten, told as the web tells its composer's leaving, or its editor's for a draft of a step; a
  // link that waited on it is followed.
  func close(told left: String) {
    room.draft = nil
    room.telemetry.event(isNew ? "roadmap_board_create" : "roadmap_step_edit", properties: ["step": left, "door": door.rawValue])
    room.root.links?.followPending(in: room.root)
  }
}
