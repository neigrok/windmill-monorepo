import DomainKit
import RoadmapDomain
import SyncAPI
import SyncCore

// The room's editors: one of each step whose page stands on the stack, New Step's, and Details'.
extension RoadmapModel {
  var openEditors: [StepEditor] { editors + [creating, stepDetails].compactMap { $0 } }

  func editor(of step: String) -> StepEditor? { editors.first { $0.step.description.utf8.elementsEqual(step.utf8) } }

  // The drafts the device keeps of a roadmap's steps; nil where the read fails, which reports.
  func keptDrafts(of tree: ID<RoadmapEntry>) -> StepDrafts? {
    do {
      return try runner.read(RoadmapEntry.scope) { (account: Reader) throws -> StepDrafts in try StepDrafts(of: tree, in: account) }
    } catch {
      report(read: error)
      return nil
    }
  }

  // Whether the device keeps words the person typed and has not saved that a delete takes with it: a step's, or where it
  // names none a whole roadmap's, those of the roadmaps under it included. Where the read fails it may, and a delete says so.
  func keepsWords(of step: String? = nil, in roadmap: String) -> Bool {
    let account = self.account
    do {
      return try runner.read(RoadmapEntry.scope) { (list: Reader) throws -> Bool in
        try StepDrafts.going(with: step.map { ID(RecordID($0)) }, of: ID(RecordID(roadmap)), in: account, from: list).contains { !$0.words.isEmpty }
      }
    } catch {
      report(read: error)
      return true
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
  func edit(_ step: String, from door: StepEditor.Door) {
    guard let open = shown, let page = open.page(of: step) else { return }
    stepDetails = editor(of: step) ?? StepEditor(of: page, in: open, by: door, room: self)
    telemetry.event("roadmap_step_edit", properties: ["step": "open", "door": door.rawValue])
  }

  // A step's Details closed, by their check or sent away. The choices are written already; a name typed and not confirmed is
  // kept, as the page's words are.
  func closeStepDetails() {
    guard let editor = stepDetails else { return }
    editor.keep()
    editor.unsaved = nil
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
