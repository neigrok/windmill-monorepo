import Foundation
import DomainKit
import RoadmapDomain
import SyncCore

// Deleting in the room (Roadmap · iOS F.9, F.27, F.29, F.31, 01.10, 06.5): a step, several steps, a kind or a whole
// roadmap. A delete asks once, where it was asked, naming what goes with it, and is final: answered, it is written and
// released at once, and the room keeps nothing to take it back with. A roadmap keeps a starting step, so a delete that
// would take every one is refused.
extension RoadmapModel {
  // The steps of the person's other roadmaps whose pointer opens a roadmap or one under it, as the domain reads them
  // (`RoadmapAccount.openers`, C-5′): what the server deletes with a roadmap that dies, and what shows Not found once the
  // step that owns a subtree goes. The steps are counted, the roadmaps that hold them named in the order Attach a Roadmap
  // lists them, a subtree by its step, and a hidden one last and by no name, as it is counted and never named; and whether
  // one of the steps opens a roadmap under it rather than it.
  struct Openers: Equatable {
    let steps: Int
    let roadmaps: [String?]
    let subtrees: Bool
  }

  // What goes with a step: the subtree it owns, what the person keeps beside the step, and what they typed of it, or of a
  // step under it, and have not saved.
  struct Belongings: Equatable {
    enum Subtree: Equatable {
      case none, unread, steps(Int)
    }

    let subtree: Subtree
    let note: Bool
    let subtasks: Int
    let links: Int
    var words = false
  }

  // The question a delete asks before anything is written, standing where it was asked. What goes is read as the question is
  // shown, but for a folder's, whose answer takes the roadmaps the question counted.
  enum Question {
    // A step's, on its Board row or on its page: the step, and the gesture that asked.
    case step(Row, by: Door)
    // Several steps', on the selection's Delete N Steps: the steps chosen.
    case steps([Row])
    // A kind's, on its row in Kinds: the kind no step wears, and the sheet that asked.
    case kind(RoadmapLegend.Entry, in: KindsSheet)
    // A roadmap's, in Roadmap Details, on its row in All Roadmaps or on its folder's page.
    case roadmap(ListedRoadmap, from: Place)
    // A folder's, on its row in All Roadmaps or on its own page, as it was asked about.
    case folder(RoomFolders.Deletion)
  }

  // A row asked about as it stands now, since the roadmap may change under its question.
  func asItStands(_ row: Row) -> Row { shown?.step(row.id) ?? row }

  func belongings(of row: Row) -> Belongings {
    let workspace = shown?.workspaces[ID(RecordID(row.id))] ?? StepWorkspace()
    let subtree: Belongings.Subtree = switch asItStands(row).opening {
    case let opening? where opening.owned: opening.face == .unread ? .unread : .steps(opening.total)
    default: .none
    }
    return Belongings(subtree: subtree, note: workspace.note != nil, subtasks: workspace.subtasks.count, links: workspace.links.count,
                      words: shown.map { keepsWords(of: row.id, in: $0.id.description) } ?? false)
  }

  // Whether the phone has read every roadmap of the person's, standing or hidden.
  var readsEveryRoadmap: Bool { account.trees.allSatisfy { !$0.own || !$0.present || $0.read == .loaded } }

  // The steps elsewhere that open the roadmap `roadmap` or one under it. None until the phone has read every roadmap of the
  // person's, standing or hidden: a step that opens it may stand in any of them, and a count from fewer says less than
  // goes.
  func openers(of roadmap: String) -> Openers? {
    guard readsEveryRoadmap else { return nil }
    let account = self.account
    let order = account.openable(from: roadmap).map(\.id)
    let place = { (tree: String) in order.firstIndex { $0.utf8.elementsEqual(tree.utf8) } ?? order.count }
    let holders = account.openers(of: roadmap).enumerated().sorted { a, b in
      (place(a.element.tree), a.offset) < (place(b.element.tree), b.offset)
    }.map(\.element)
    let opensUnder = { (holder: PointingSteps) in
      let tree = account.trees.first { $0.id.utf8.elementsEqual(holder.tree.utf8) }
      return holder.steps.contains { step in tree?.pointer(on: step).map { !$0.opens.utf8.elementsEqual(roadmap.utf8) } ?? false }
    }
    return Openers(steps: holders.reduce(0) { $0 + $1.steps.count }, roadmaps: holders.map { holder in
      let location = account.location(of: holder.tree)
      return location.standing == .standing ? ListedRoadmap.name(of: location.title) : nil
    }, subtrees: holders.contains(where: opensUnder))
  }

  func askDelete(_ step: String, by door: Door) {
    guard let row = shown?.step(step) else { return }
    if door == .page { telemetry.event("roadmap_board_step_action", properties: ["surface": "document", "action": "delete"]) }
    editor(of: row.id)?.keep()
    question = .step(row, by: door)
  }

  func askDelete(_ roadmap: ListedRoadmap, from place: Place) {
    telemetry.event("roadmap_deletion", properties: ["step": "ask", "door": place.rawValue])
    question = .roadmap(roadmap, from: place)
  }

  // The question's answer: Delete Step, Delete N Steps, Delete Kind, Delete Roadmap or Delete N Roadmaps Too deletes what was
  // asked of; closed any other way, nothing is written.
  func answer(delete confirmed: Bool) {
    guard let asked = question else { return }
    question = nil
    switch asked {
    case .step(let row, let door):
      telemetry.event("roadmap_board_delete", properties: ["step": confirmed ? "confirm" : "cancel", "view": "board"])
      if confirmed { delete(row, by: door) }
    case .steps(let rows):
      telemetry.event("roadmap_board_delete", properties: ["step": confirmed ? "confirm" : "cancel", "view": "board"])
      if confirmed { selection?.delete(rows) }
    case .kind(let entry, let sheet):
      telemetry.event("roadmap_kinds", properties: ["step": confirmed ? "confirm" : "cancel"])
      if confirmed { sheet.remove(entry.id) }
    case .roadmap(let roadmap, let place):
      telemetry.event("roadmap_deletion", properties: ["step": confirmed ? "confirm" : "cancel"])
      if confirmed { delete(roadmap, from: place) }
    case .folder(let asked):
      if confirmed { folders.delete(asked) }
      else { telemetry.event("roadmap_folder", properties: ["step": "cancel", "door": asked.place.rawValue]) }
    }
  }

  // A folder's other answer, Delete Folder Only: its roadmaps stay.
  func answerUngroup() {
    guard case .folder(let asked) = question else { return }
    question = nil
    folders.ungroup(asked)
  }

  // Delete Step: the step alone goes, with what was being written of it, and the room stands on the Board. A step that came to be
  // the roadmap's only start while the question stood stays, and the foot says why.
  func delete(_ row: Row, by door: Door) {
    guard let open = shown else { return }
    guard !open.effects(of: [row.id]).takesEveryStart else {
      telemetry.event("roadmap_write_refused", properties: ["write": "DeleteNode", "refusal": "startingStep"])
      return show(.refused(.keepsStartingStep))
    }
    guard write(DeleteStep(tree: open.id, step: ID(RecordID(row.id))), as: "DeleteNode").committed != nil else { return }

    editor(of: row.id)?.forget()
    path = []
    telemetry.event("roadmap_board_delete", properties: ["step": "delete", "door": door.rawValue, "view": "board"])
  }

  // Delete Roadmap: once the list is read without it the room opens the most recent other roadmap, or holds none.
  func delete(_ roadmap: ListedRoadmap, from place: Place) {
    let openers = openers(of: roadmap.id)
    guard write(DeleteRoadmap(tree: ID(RecordID(roadmap.id))), as: "deleteRoadmap").committed != nil else { return }

    details = nil
    telemetry.event("roadmap_deletion", properties: ["step": "delete", "door": place.rawValue,
                                                     "openers": openers.map { $0.steps == 0 ? "none" : "some" } ?? "unknown"])
  }
}

extension RoadmapModel.Belongings {
  // Those of a step a proposal removes, which owns no subtree: its links are the person's own, as a delete counts them.
  init(of held: ReplacedWords.Held) {
    self.init(subtree: .none, note: !held.note.isEmpty, subtasks: held.subtasks.count, links: held.links.count)
  }
}
