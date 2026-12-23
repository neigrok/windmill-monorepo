import Foundation
import Observation
import DomainKit
import RoadmapDomain
import SyncAPI
import SyncCore

// What a person writes of one step (Roadmap · iOS S.9 to S.16): the words edited where they stand on its page, what its
// Details set, and everything New Step holds before Create. It stands over the domain's one draft (`StepDraft`), which knows
// its step, what the step held as last read and what the person has made of it. The editor keeps the draft on this device as
// it is typed, reads the phone's copy anew under it, asks before words go that stand nowhere else, and writes what the person
// confirms as one gesture.
@Observable @MainActor
final class StepEditor: Identifiable {
  // The gesture that raised New Step or Details, or opened the page, as the events name it: the foot's +, New Step on a
  // roadmap with no step, or on a Find that matched nothing, a Board row's long-press menu, or the step's page.
  enum Door: String {
    case foot, empty, find, menu, page
  }

  // What the editor asks before words go: whether the draft does, which Back may have asked for, or the note, which the
  // check asks where it would save a note with no word left, and the note's own Delete.
  enum Question: Equatable {
    case discard(goesBack: Bool)
    case deleteNote(saves: Bool)
  }

  // Why the last confirmation wrote nothing, so the words stand only here: the roadmap is at its limit, or the write came to
  // nothing.
  enum Unsaved {
    case full, failed
  }

  // A list's steps as it groups them (S.15): the ones it may take, the chosen first, and the ones that would close a loop.
  struct Choices {
    let offered: [RoadmapModel.Row]
    let blocked: [RoadmapModel.Row]
  }

  // How long the words rest before the device keeps them.
  static let keepsAfter = Duration.seconds(1)

  unowned let room: RoadmapModel
  // The roadmap the draft writes to.
  let tree: DomainKit.ID<RoadmapEntry>
  let door: Door
  // The engine's binding the room last read the roadmap under, the only one the device keeps the draft under. A sign-in that
  // takes the roadmap along takes the draft too.
  private var seat: ActiveBinding?
  // The roadmap as last read while it held the step.
  private(set) var open: RoadmapModel.OpenRoadmap
  private(set) var draft: StepDraft {
    didSet { if draft != oldValue { keepSoon() } }
  }
  // The step went on another device while the draft holds words of it.
  private(set) var isGone = false
  private(set) var unsaved: Unsaved?
  var question: Question?
  // The step's subtasks and links as last read, which a line renames.
  @ObservationIgnored private var items: Set<String>
  @ObservationIgnored private var keeping: Task<Void, Never>?

  // A step's editor, over the words the device kept of it, which follow the step as it stands now.
  init(of page: RoadmapModel.OpenStep, in open: RoadmapModel.OpenRoadmap, by door: Door, room: RoadmapModel) {
    let step = DomainKit.ID<RoadmapStep>(RecordID(page.row.id))
    let kept = room.keptDrafts(of: open.id)?.draft(of: step)
    var draft = kept ?? StepDraft(of: step, holding: page.held)
    draft.follow(page.held, items: page.items)
    self.room = room
    self.open = open
    self.door = door
    self.draft = draft
    tree = open.id
    seat = room.root.seat
    items = page.items
    if draft.isChanged { room.telemetry.event("roadmap_step_edit", properties: ["step": "resume", "door": door.rawValue]) }
  }

  // New Step's editor: over the new step's draft the device kept, else a new one, whose step takes its id now. The words a
  // Find looked for name a step with no name yet, and the step whose menu asked for the next is one it requires.
  init(newIn open: RoadmapModel.OpenRoadmap, named typed: String, after followed: String?, by door: Door, room: RoadmapModel) {
    let kept = room.keptDrafts(of: open.id)?.new
    var draft = kept ?? StepDraft(new: room.runner.mint(RoadmapStep.self, in: open.id.tree), after: followed)
    if draft.held.fields.label.isEmpty { draft.held.fields.label = RoadmapSpecs.label.holding(typed) }
    if let followed, !draft.held.fields.requires.contains(followed) { draft.held.fields.requires.append(followed) }
    if draft.line?.isReady == true { draft.takeLine() } else { draft.line = nil }
    draft.follow(open.tree)
    self.room = room
    self.open = open
    self.door = door
    self.draft = draft
    tree = open.id
    seat = room.root.seat
    items = []
    if kept != nil { room.telemetry.event("roadmap_board_create", properties: ["step": "resume", "door": door.rawValue]) }
  }

  var step: DomainKit.ID<RoadmapStep> { draft.step }
  var isNew: Bool { draft.isNew }

  // A field of the step took the keyboard where none had it.
  func began() {
    room.telemetry.event("roadmap_step_edit", properties: ["step": "start", "door": door.rawValue])
  }

  // Whether the room still shows the roadmap the draft writes to, and in it the step.
  var stands: Bool {
    guard let now = room.shown, now.id == tree else { return false }
    return isNew || now.step(step.description) != nil
  }

  // MARK: - What the fields hold, no more of a text than the domain takes

  var name: String {
    get { draft.held.fields.label }
    set { draft.held.fields.label = RoadmapSpecs.label.holding(newValue) }
  }

  var description: String {
    get { draft.held.fields.description }
    set { draft.held.fields.description = RoadmapSpecs.description.holding(newValue) }
  }

  var note: String {
    get { draft.held.note }
    set { draft.held.note = RoadmapSpecs.note.holding(newValue) }
  }

  // The line being written. An address that arrives whole, as a pasted one does, makes a subtask's line a link's.
  var line: String {
    get { draft.line?.text ?? "" }
    set {
      var line = draft.line ?? StepDraft.Line(.subtask)
      let pastes = newValue.count > line.text.count + 1 && StepDraft.Line.isAddress(newValue)
      if pastes, line.kind == .subtask, line.renames == nil { line.kind = .link }
      line.text = line.spec.holding(newValue)
      draft.line = line
    }
  }

  // MARK: - The device's copy of the draft

  // The device keeps the draft while it holds words the person has not confirmed, and lets it go once it holds none. Under
  // another binding the words are another account's, whose row this is not.
  func keep() {
    keeping?.cancel()
    guard room.root.seat == seat else { return }
    _ = room.write(KeepStepDraft(draft.isChanged ? draft : nil, of: step, in: tree), as: "draft")
  }

  private func keepSoon() {
    keeping?.cancel()
    keeping = Task { [weak self, wait = room.wait] in
      guard (try? await wait(Self.keepsAfter)) != nil, !Task.isCancelled else { return }
      self?.keep()
    }
  }

  // The room read the phone's copy anew. What the person left alone follows the step, and what they typed stays theirs. A
  // step deleted elsewhere leaves the words standing, and confirming them brings it back.
  func follow() {
    guard let now = room.shown, now.id == tree else { return }
    seat = room.root.seat
    if isNew {
      open = now
      draft.follow(now.tree)
      return
    }
    guard let page = now.page(of: step.description) else {
      guard !isGone, draft.isChanged else { return }
      isGone = true
      draft.followDeletion()
      return
    }
    (open, items, isGone) = (now, page.items, false)
    draft.follow(page.held, items: page.items)
  }

  // MARK: - Confirming and letting go

  // The check over the keyboard, or Create: the note by the kit's own save, which merges it with what another device wrote,
  // then everything else, with the device's copy of the draft let go in the same write. What is refused or fails leaves the
  // words standing. A note left with no word of it asks first.
  func confirm() {
    guard draft.isReady else { return }
    guard !draft.deletesNote else {
      question = .deleteNote(saves: true)
      return
    }
    guard saveNote() else { return }

    var written = draft
    if written.line?.kind == .shared { written.takeLine() }
    guard write(written, leaving: isNew ? nil : StepDraft(of: step, holding: written.held)), isNew else { return }

    room.creating = nil
    room.reading.bring([step.description], intoView: true)
    room.feel(.success)
  }

  // Delete Note, the question's one answer: the note goes, and where the check asked, the rest is saved.
  func deleteNote() {
    guard case .deleteNote(let saves) = question else { return }
    question = nil
    draft.held.note = ""
    if saveNote(), saves { confirm() }
  }

  // The question sent away: the note stays as it was.
  func keepNote() {
    guard case .deleteNote = question else { return }
    question = nil
    if draft.deletesNote { draft.held.note = draft.base.note }
  }

  // The note alone, over what the draft last read of the step. The rest of the draft stays unconfirmed.
  private func saveNote() -> Bool {
    guard var note = draft.note(in: tree) else { return true }
    let deletes = draft.deletesNote
    switch room.write(&note, as: "note") {
    case .committed: room.telemetry.event("roadmap_board_workspace", properties: ["action": deletes ? "noteDelete" : "noteSave"])
    case .unchanged: break
    case .refused, .failed, .overtaken:
      unsaved = .failed
      return false
    }
    var now = draft.base
    now.note = draft.held.note
    draft = draft.standing(over: now)
    return true
  }

  // The cross, or Back. Words that stand nowhere else ask once; the rest goes at once.
  func cancel(goesBack: Bool = false) {
    guard draft.asksBeforeGoing else { return letGo(told: "cancel") }
    question = .discard(goesBack: goesBack)
  }

  // Discard, the question's one answer.
  func discard() { letGo(told: "discard") }

  private func letGo(told left: String) {
    question = nil
    room.telemetry.event(isNew ? "roadmap_board_create" : "roadmap_step_edit", properties: ["step": left, "door": door.rawValue])
    forget()
    if isNew { room.creating = nil }
    if isGone { room.path = [] }
  }

  // The draft goes, here and from the device.
  func forget() {
    if !isNew { draft = StepDraft(of: step, holding: draft.base) }
    unsaved = nil
    keeping?.cancel()
    _ = room.write(KeepStepDraft(nil, of: step, in: tree), as: "draft")
  }

  // Return on the line: it is written alone, and the next one starts where it was a new one. The rest of the draft stays
  // unconfirmed. A link the step shares is one of its links, which are written whole.
  func enter() {
    guard let line = draft.line, !line.isUntouched, line.isReady else { return }
    let next = line.renames == nil ? StepDraft.Line(line.kind == .shared ? .shared : .subtask) : nil
    guard line.kind != .shared else {
      var taken = isNew ? draft : StepDraft(of: step, holding: draft.base)
      taken.line = line
      taken.takeLine()
      draft.line = next
      if !set({ $0.fields.links = taken.held.fields.links }) { draft.line = line }
      return
    }

    var alone = StepDraft(of: step, holding: draft.base)
    alone.line = line
    var rest = draft
    rest.line = next
    write(alone, leaving: rest)
  }

  // One part of the step chosen, or its name confirmed in Details: written at once over what the step holds, whatever else
  // the draft holds left unconfirmed. New Step's draft takes it.
  @discardableResult
  func set(_ change: (inout StepDraft.Held) -> Void) -> Bool {
    guard !isNew else {
      change(&draft.held)
      return true
    }
    var now = draft.base
    change(&now)
    guard now != draft.base else { return true }

    var chosen = StepDraft(of: step, holding: draft.base)
    chosen.held = now
    return write(chosen, leaving: draft.standing(over: now))
  }

  // One gesture of the domain's acts. Written, `rest` is what the person has yet to confirm.
  @discardableResult
  private func write(_ written: StepDraft, leaving rest: StepDraft?) -> Bool {
    let kept = rest.flatMap { $0.isChanged ? $0 : nil }
    let landing = isNew ? lands?.column : nil
    switch room.write(written.acts(in: tree, leaving: kept), as: isNew ? "CreateNode" : "EditNode") {
    case .committed: tell(written, landing: landing)
    case .unchanged: break
    case .refused(.full):
      unsaved = .full
      return false
    case .refused, .failed, .overtaken:
      unsaved = .failed
      return false
    }
    unsaved = nil
    if let rest { draft = rest }
    keeping?.cancel()
    return true
  }

  // What was written, told by its parts and never by a word of them.
  private func tell(_ written: StepDraft, landing: BoardRead.Column.Name?) {
    let now = written.held
    let was = written.base
    guard !isNew else {
      room.telemetry.event("roadmap_board_create", properties: ["step": "saved", "column": (landing ?? .upNext).rawValue])
      guard let opened = now.roadmap else { return }
      return room.telemetry.event("roadmap_tree_attach", properties: ["step": "attach", "door": "form", "target": room.target(of: opened)])
    }
    if now.fields != was.fields {
      room.telemetry.event("roadmap_board_edit", properties: [
        "step": "saved", "name": String(now.fields.label != was.fields.label), "description": String(now.fields.description != was.fields.description),
        "kind": String(now.fields.color != was.fields.color), "prerequisites": String(now.fields.requires != was.fields.requires),
        "opens": String(now.fields.opens != was.fields.opens), "links": String(now.fields.links != was.fields.links),
      ])
    }
    guard let line = written.line, !line.isUntouched else { return }
    let action = switch (line.kind, line.renames) {
    case (.subtask, nil): "subtaskAdd"
    case (.subtask, _): "subtaskRename"
    case (.link, nil), (.shared, nil): "linkAdd"
    case (.link, _), (.shared, _): "linkRename"
    }
    room.telemetry.event("roadmap_board_workspace", properties: ["action": action])
  }
}

// The line at the end of a list, and a standing one renamed in its place (S.9, S.16).
extension StepEditor {
  // The list's field took the keyboard: a line of its kind starts where none is being written.
  func startLine(_ kind: StepDraft.Line.Kind) {
    if draft.line == nil { draft.line = StepDraft.Line(kind) }
  }

  // A symbol over the keyboard turns the line into a link's, and back.
  func turnLine() {
    draft.line?.kind = draft.line?.kind == .link ? .subtask : .link
  }

  // The other symbol makes the line's words the step's note, where it has none.
  var takesNote: Bool { TextSpec.isBlank(draft.held.note) && TextSpec.isBlank(draft.base.note) }

  func makeNote() {
    note = line
    draft.line = nil
  }

  // Rename, in a line's long-press menu, which stands only while no other line is being written.
  func rename(_ item: String, _ kind: StepDraft.Line.Kind, called name: String) {
    draft.line = StepDraft.Line(renaming: item, kind, called: name)
  }

  func renames(_ item: String) -> Bool { draft.line?.renames == item }

  // A line with nothing written on it goes with the keyboard, and a line's cross drops it.
  func dropLine() { draft.line = nil }

  // The list the line stands in was left: an address is a link, which stays on the step's page where it could not be saved,
  // and what is no address yet goes.
  func leaveLine() {
    enter()
    if draft.line?.isUntouched == true || draft.line?.isReady == false { dropLine() }
  }

  // The words typed on a line that its list has yet to take.
  var writesLine: Bool { draft.line?.isUntouched == false }
}

// Where the step sits, as Details and New Step offer it (S.12 to S.15), read from the roadmap as the domain leaves it with
// the draft's two sides.
extension StepEditor {
  var fields: StepDraftFields { draft.held.fields }
  var kinds: [RoadmapLegend.Choice] { open.legend.choices }
  // The person's own lines of the step, and the roadmap it opens or owns; none of either on a new step.
  var workspace: StepWorkspace { open.workspaces[step] ?? StepWorkspace() }
  var opening: RoadmapModel.Opened? { open.step(step.description)?.opening }

  // Whether the step shares fewer links than the domain takes.
  var takesLink: Bool { fields.links.count < RoadmapSpecs.links.max }

  func removeLink(at place: Int) {
    set { $0.fields.links.remove(at: place) }
  }

  // Whether the roadmap holds another step to require or to open.
  var offersSteps: Bool { open.tree.index.ids.contains { !$0.utf8.elementsEqual(step.description.utf8) } }

  // The names of the steps on one side, in the roadmap's order.
  func names(_ side: StepDraftFields.Side) -> [String] {
    let chosen = Set(fields.chosen(side))
    return open.tree.index.ids.filter(chosen.contains).compactMap { open.step($0)?.name }
  }

  // A list's steps (S.15): the ones chosen as it opened, then Up next, Locked and Done, each in the roadmap's order. A
  // search keeps the names that hold the words typed, in any case.
  func choices(of side: StepDraftFields.Side, first: [String], finding query: String) -> Choices {
    let loops = Set(fields.blocked(side, of: step.description, over: open.graph))
    let sought = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
    let others = open.tree.index.ids.filter { !$0.utf8.elementsEqual(step.description.utf8) }.compactMap { open.step($0) }
      .filter { sought.isEmpty || $0.name.lowercased().contains(sought) }
    let rest = [BoardRead.Column.Name.upNext, .locked, .done].flatMap { (column: BoardRead.Column.Name) -> [RoadmapModel.Row] in
      others.filter { $0.card.column == column && !first.contains($0.id) }
    }
    return Choices(offered: others.filter { first.contains($0.id) } + rest.filter { !loops.contains($0.id) }, blocked: rest.filter { loops.contains($0.id) })
  }

  func toggle(_ row: RoadmapModel.Row, in side: StepDraftFields.Side) {
    var chosen = fields.chosen(side)
    if let place = chosen.firstIndex(of: row.id) { chosen.remove(at: place) } else { chosen.append(row.id) }
    set { held in
      switch side {
      case .requires: held.fields.requires = chosen
      case .opens: held.fields.opens = chosen
      }
    }
  }

  // Where a new step lands once it is created, as the domain reads it.
  var lands: EffectsRead.Lands? { draft.lands(over: open.graph, in: room.account) }
}

extension RoadmapModel.OpenStep {
  // What the step holds of what a draft sets; a subtree it owns is none of it, since nothing changes that.
  var held: StepDraft.Held {
    let fields = StepDraftFields(label: row.step.label, description: row.step.description, color: row.step.color,
                                 requires: requires.map(\.id), opens: opens.map(\.id), links: row.step.links)
    return StepDraft.Held(fields: fields, roadmap: row.opening.flatMap { $0.owned ? nil : $0.tree }, note: workspace.note?.text ?? "")
  }

  // The lines a draft may rename: the subtasks and the private links by their ids, and the shared links by their addresses.
  var items: Set<String> {
    Set(workspace.subtasks.map(\.id.description) + workspace.links.map(\.id.description) + row.step.links.map(\.url))
  }
}

// The room's editors: one of each step whose page stands on the stack, New Step's, and Details'.
extension RoadmapModel {
  var openEditors: [StepEditor] { editors + [creating, stepDetails].compactMap { $0 } }

  func editor(of step: String) -> StepEditor? { editors.first { $0.step.description.utf8.elementsEqual(step.utf8) } }

  // The drafts the device keeps of a roadmap's steps; none where the read fails, which reports.
  func keptDrafts(of tree: ID<RoadmapEntry>) -> StepDrafts? {
    do {
      return try runner.read(RoadmapEntry.scope) { (account: Reader) throws -> StepDrafts in try StepDrafts(of: tree, in: account) }
    } catch {
      report(read: error)
      return nil
    }
  }

  // New Step, at the Board's foot, on a roadmap with no step and on a Find that matched nothing, and Add Next Step in a
  // step's menus. A roadmap already at the steps the rule book's registry lets it hold refuses where the gesture is made,
  // and nothing opens (F.28).
  func newStep(from door: StepEditor.Door, named typed: String = "", after step: String? = nil) {
    guard let open = shown, takesSteps(at: door == .find ? .foundStep : .newStep) else { return }
    creating = StepEditor(newIn: open, named: typed, after: step, by: door, room: self)
    telemetry.event("roadmap_board_create", properties: ["step": "open", "door": door.rawValue, "view": view(of: open).rawValue])
  }

  // Edit Details, in the … menu of a step's page, over the page's own editor, and Edit in a Board row's long-press menu.
  func edit(_ step: OpenStep, from door: StepEditor.Door) {
    guard let open = shown else { return }
    stepDetails = editor(of: step.row.id) ?? StepEditor(of: step, in: open, by: door, room: self)
    telemetry.event("roadmap_step_edit", properties: ["step": "open", "door": door.rawValue])
  }

  // A step's Details closed, by their check or sent away. The choices are written already; a name typed and not confirmed is
  // kept, as the page's words are.
  func closeStepDetails() {
    guard let editor = stepDetails else { return }
    editor.keep()
    stepDetails = nil
    telemetry.event("roadmap_step_edit", properties: ["step": "close"])
  }

  // New Step and Details go with their words kept: a link was followed, their step or their roadmap went elsewhere, or
  // another account took the phone.
  func putStepAway() {
    for editor in [creating, stepDetails].compactMap({ $0 }) { editor.keep() }
    (creating, stepDetails) = (nil, nil)
    root.readSetAside()
  }

  // Each step whose page stands on the stack has one editor while it does. One that leaves keeps its words on the device.
  func seatEditors() {
    guard owns else { return }
    var seated: [StepEditor] = []
    for visit in path {
      guard case .step(let step, _) = visit, !seated.contains(where: { $0.step.description == step }) else { continue }
      let made = shown.flatMap { (open: OpenRoadmap) -> StepEditor? in
        open.page(of: step).map { StepEditor(of: $0, in: open, by: .page, room: self) }
      }
      if let editor = editor(of: step) ?? made { seated.append(editor) }
    }
    let left = editors.filter { editor in !seated.contains { $0 === editor } }
    editors = seated
    for editor in left { editor.keep() }
    if left.contains(where: \.isGone) { root.readSetAside() }
  }
}
