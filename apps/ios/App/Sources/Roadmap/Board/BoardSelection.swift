import Foundation
import Observation
import DomainKit
import RoadmapDomain
import SyncCore
import SyncObservation

// Several of the Board's steps selected at once (Roadmap · iOS F.29, F.31, F.32): the system's edit mode over the Board's
// list, started by Select in a row's menu or Select Steps in the title menu, and ended by the checkmark or by an act.
// Recolor moves every step chosen to one of the six kinds, as the web's `BulkRecolor`, and Delete N Steps asks once and
// deletes them, as the web's `BulkDelete`, each one gesture through the room's write door. A roadmap keeps a starting step:
// Delete on a selection that holds every one, as it is asked or as a sync left it by the answer, says so over itself, and
// Recolor still works. What is chosen is what the Board shows: a step the Board stops showing leaves the selection, as the
// web's selection drops it.
@Observable @MainActor
final class BoardSelection {
  @ObservationIgnored private let _$observationRegistrar = DidSetRegistrar()
  // The gesture that started it, as its event names it: a row's long-press menu, or the title menu; and what ended it,
  // the checkmark, or an act on the steps chosen.
  enum Door: String {
    case menu, title
  }

  enum Ending: String {
    case done, act
  }

  unowned let room: RoadmapModel
  // The roadmap whose steps are chosen.
  let tree: DomainKit.ID<RoadmapEntry>
  // The steps chosen, by their ids, as the list's edit mode holds them.
  var steps: Set<String>

  init(_ steps: Set<String>, of tree: DomainKit.ID<RoadmapEntry>, in room: RoadmapModel) {
    self.room = room
    self.tree = tree
    self.steps = steps
  }

  // The roadmap selected in, while it is the open one.
  var open: RoadmapModel.OpenRoadmap? {
    guard let open = room.shown, open.id == tree else { return nil }
    return open
  }

  // The steps chosen, in the roadmap's order.
  var rows: [RoadmapModel.Row] {
    guard let open else { return [] }
    return open.tree.index.ids.filter { steps.contains($0) }.compactMap { (step: String) -> RoadmapModel.Row? in open.step(step) }
  }

  // The kinds the steps chosen wear, by their names, in the legend's order: what Recolor says it would change.
  var kinds: [String] {
    let worn = Set(rows.map(\.step.color))
    return (open?.legend.entries ?? []).filter { worn.contains($0.hue) }.map(\.name)
  }

  // The steps the Board shows, which are what Select All takes.
  var kept: Set<String> {
    guard let open else { return [] }
    return Set(room.reading.shown(in: open).groups.flatMap { (group: RoadmapModel.Group) -> [String] in group.rows.map(\.id) })
  }

  // Every step the Board shows is chosen, so the bar offers Deselect All.
  var holdsEveryKept: Bool {
    let kept = kept
    return !kept.isEmpty && kept.isSubset(of: steps)
  }

  // Select All takes every step the Board shows; Deselect All chooses none.
  func selectAll() {
    steps = holdsEveryKept ? [] : kept
  }

  // The Board shows these steps now: a step it no longer shows is chosen no longer.
  func keep(_ shown: Set<String>) {
    if !steps.isSubset(of: shown) { steps.formIntersection(shown) }
  }

  // A kind chosen under Recolor: every step chosen wears its hue, in one gesture, and the selection ends. A choice that
  // changes no step writes nothing and stays.
  func recolor(_ hue: String) {
    let rows = rows
    guard let open, !rows.isEmpty else { return }
    let acts = rows.map { (row: RoadmapModel.Row) -> AnyActAction<RoadmapRefusal> in
      AnyActAction(ChangeStep(tree: open.id, step: DomainKit.ID(RecordID(row.id)), changes: RoadmapStep.Changes(color: hue)))
    }
    guard room.write(acts, as: "BulkRecolor").committed != nil else { return }

    room.telemetry.event("roadmap_board_bulk", properties: ["step": "recolor", "count": RoadmapModel.bucket(rows.count)])
    room.endSelecting(via: .act)
  }

  // Delete N Steps asks once, on the button, or says there why it cannot.
  func askDelete() {
    let rows = rows
    guard let open, !rows.isEmpty, leavesAStart(rows, in: open) else { return }
    room.question = .steps(rows)
  }

  // Whether the roadmap keeps a starting step once these go. Where it would keep none, Delete N Steps says so.
  func leavesAStart(_ rows: [RoadmapModel.Row], in open: RoadmapModel.OpenRoadmap) -> Bool {
    guard open.effects(of: rows.map(\.id)).takesEveryStart else { return true }
    room.refusing = .deletedSteps
    room.telemetry.event("roadmap_board_bulk", properties: ["step": "delete_refused", "reason": "last_root"])
    return false
  }

  // The question answered Delete N Steps: every step chosen goes in one gesture, and the selection ends.
  func delete(_ rows: [RoadmapModel.Row]) {
    guard let open, !rows.isEmpty, leavesAStart(rows, in: open) else { return }
    let acts = rows.map { (row: RoadmapModel.Row) -> AnyActAction<RoadmapRefusal> in
      AnyActAction(DeleteStep(tree: open.id, step: DomainKit.ID(RecordID(row.id))))
    }
    guard room.write(acts, as: "BulkDelete").committed != nil else { return }

    room.telemetry.event("roadmap_board_delete", properties: ["step": "delete", "door": "bulk", "view": "board"])
    room.telemetry.event("roadmap_board_bulk", properties: ["step": "delete", "count": RoadmapModel.bucket(rows.count)])
    room.endSelecting(via: .act)
  }
}
