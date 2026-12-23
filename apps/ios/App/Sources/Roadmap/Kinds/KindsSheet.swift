import Foundation
import DomainKit
import RoadmapDomain
import SyncCore

// Kinds (Roadmap · iOS 06.1 to 06.6, F.20) over one roadmap: where it was opened, and that roadmap, whose kinds its acts
// change, each one act of the domain through the room's write door, applied as it is made. An act writes only while its
// roadmap is the open one: a genesis kind or a hue is the same subject on every roadmap, so the words of a page the room
// has left, as a delete on another device leaves it, would otherwise change the roadmap open now. Each
// acts on an entry by its subject, as the legend holds it when the act is made, so an act from a screen drawn a moment
// before reads what stands now: a kind a step has come to wear is not removed, as the web's legend reads its live steps
// against a stale click. Each is told as the web tells a legend's edit, and refused or failed it changes nothing the list
// shows.
@MainActor
final class KindsSheet: Identifiable {
  // Where Kinds was opened: Roadmap Details, or Edit Kinds in the step form's Kind list.
  enum Door: String {
    case details, form
  }

  unowned let room: RoadmapModel
  let door: Door
  // The roadmap whose kinds the sheet changes.
  let tree: DomainKit.ID<RoadmapEntry>
  // The kind Add Kind made, whose page opens with Name focused.
  var naming: RoadmapLegend.Subject?

  init(from door: Door, over tree: DomainKit.ID<RoadmapEntry>, in room: RoadmapModel) {
    self.room = room
    self.door = door
    self.tree = tree
  }

  // The sheet's roadmap, while it is the open one.
  var open: RoadmapModel.OpenRoadmap? {
    guard let open = room.shown, open.id == tree else { return nil }
    return open
  }

  // A kind's page pushed inside the sheet.
  func kindOpened() {
    room.telemetry.event("roadmap_kinds", properties: ["step": "kind"])
  }

  // Add Kind: a kind at once, unnamed, on the first hue no entry has. It answers the kind, whose page opens.
  func addKind() -> RoadmapLegend.Subject? {
    guard let open, let hue = open.legend.freeHue else { return nil }
    guard let made = room.write(CreateKind(tree: tree, kind: NewKind(hue: hue)), as: "AddKind").committed else { return nil }
    room.telemetry.event("roadmap_board_edit", properties: ["step": "saved", "legend": "add"])
    return .kind(made.description)
  }

  // A name or a description as far as the domain takes it, written as the field leaves it. A hue no kind names becomes a
  // kind wearing it, with what was typed. It answers the subject the words now stand on.
  func name(_ subject: RoadmapLegend.Subject, _ typed: String) -> RoadmapLegend.Subject {
    word(subject, label: RoadmapSpecs.kindLabel.holding(typed), told: "rename")
  }

  func describe(_ subject: RoadmapLegend.Subject, _ typed: String) -> RoadmapLegend.Subject {
    word(subject, description: RoadmapSpecs.kindDescription.holding(typed), told: "describe")
  }

  // Words that change nothing write nothing.
  func word(_ subject: RoadmapLegend.Subject, label: String? = nil, description: String? = nil, told edit: String) -> RoadmapLegend.Subject {
    guard let open, let entry = open.legend.entry(subject), label.map({ $0 != entry.kind?.label ?? "" }) ?? true,
          description.map({ $0 != entry.description }) ?? true else { return subject }
    let name = edit == "rename" ? "RenameKind" : "DescribeKind"
    guard let kind = entry.kind else {
      let made = NewKind(hue: entry.hue, label: label ?? "", description: description ?? "")
      guard let kind = room.write(CreateKind(tree: tree, kind: made), as: name).committed else { return subject }
      room.telemetry.event("roadmap_board_edit", properties: ["step": "saved", "legend": edit])
      return .kind(kind.description)
    }
    let change = ChangeKind(tree: tree, kind: DomainKit.ID(RecordID(kind.id)), label: label, description: description)
    guard room.write(change, as: name).committed != nil else { return subject }
    room.telemetry.event("roadmap_board_edit", properties: ["step": "saved", "legend": edit])
    return subject
  }

  // A hue no entry has, chosen in a kind's Color list: the kind takes it and every step that wore the kind's hue with it,
  // the domain's `RecolourKind`; a hue no kind names moves its steps to the new hue in one gesture. The steps' colour is
  // the receipt (06.6). It answers the subject the colour now stands on.
  func recolour(_ subject: RoadmapLegend.Subject, to hue: String) -> RoadmapLegend.Subject {
    guard let open, let entry = open.legend.entry(subject), hue != entry.hue, open.legend.wearer(of: hue) == nil else { return subject }
    if let kind = entry.kind {
      guard room.write(RecolourKind(tree: tree, kind: DomainKit.ID(RecordID(kind.id)), hue: hue), as: "RecolorKind").committed != nil else {
        return subject
      }
      room.telemetry.event("roadmap_board_edit", properties: ["step": "saved", "legend": "recolor"])
      return subject
    }
    let wearers = open.tree.index.nodes.filter { $0.color.utf8.elementsEqual(entry.hue.utf8) }
    let acts = wearers.map { (step: RoadmapDomain.Step) -> AnyActAction<RoadmapRefusal> in
      AnyActAction(ChangeStep(tree: tree, step: DomainKit.ID(RecordID(step.id)), changes: RoadmapStep.Changes(color: hue)))
    }
    guard room.write(acts, as: "RecolorKind").committed != nil else { return subject }
    room.telemetry.event("roadmap_board_edit", properties: ["step": "saved", "legend": "recolor"])
    return .hue(hue)
  }

  // Delete in the list's edit mode, or a row's swipe, asks on the kind's row: its name and its description go with it.
  func askDelete(_ entry: RoadmapLegend.Entry) {
    room.question = .kind(entry, in: self)
  }

  // The question answered Delete Kind: a kind no step wears goes, and its row once the phone's copy is read without it.
  func remove(_ subject: RoadmapLegend.Subject) {
    guard let entry = open?.legend.entry(subject), let kind = entry.kind, entry.removable,
          room.write(DeleteKind(tree: tree, kind: DomainKit.ID(RecordID(kind.id))), as: "RemoveKind").committed != nil else { return }

    room.telemetry.event("roadmap_board_edit", properties: ["step": "saved", "legend": "remove"])
  }
}

extension RoadmapModel {
  // Edit Kinds, in the step form's Kind list: Kinds stands over the form.
  func editKinds() {
    guard let shown else { return }
    kinds = KindsSheet(from: .form, over: shown.id, in: self)
    telemetry.event("roadmap_kinds", properties: ["step": "open", "door": KindsSheet.Door.form.rawValue])
  }

  // The close button, or the sheet sent away.
  func closeKinds() {
    guard kinds != nil else { return }
    kinds = nil
    telemetry.event("roadmap_kinds", properties: ["step": "close"])
  }
}
