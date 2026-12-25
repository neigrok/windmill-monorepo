import Foundation
import Observation
import DomainKit
import RoadmapDomain
import SyncAPI
import SyncCore
import SyncObservation

// Roadmap Details (Roadmap · iOS F.20) over one roadmap: its name, which is written as its field leaves it, and the pages
// pushed inside the sheet, its guide, its kinds and its Activity. The guide is read, and written, while its page stands. The
// sheet follows the phone's copy: once its roadmap is not the open one it closes, unless its guide holds the person's
// words, which then stays on what it last read until Save or Discard; read under another binding, the account changed, it
// closes whatever it holds.
@Observable @MainActor
final class DetailsSheet: Identifiable {
  @ObservationIgnored private let _$observationRegistrar = DidSetRegistrar()
  enum Page: Hashable {
    case guide, kinds, kind(RoadmapLegend.Subject), activity
  }

  unowned let room: RoadmapModel
  // The roadmap the sheet is about, and the engine's binding the room read it under as the sheet opened.
  let tree: DomainKit.ID<RoadmapEntry>
  let seat: ActiveBinding?
  let kinds: KindsSheet
  // The guide while its page stands.
  private(set) var guide: GuideSheet?
  // The name as typed, as much of it as the domain takes, and the one the phone's copy last held.
  var name: String {
    didSet { if name != RoadmapSpecs.title.holding(name) { name = RoadmapSpecs.title.holding(name) } }
  }
  @ObservationIgnored private var held: String
  // The pages pushed, the one on screen last. Each is told as it opens.
  var path: [Page] = [] {
    didSet {
      if guide != nil, !path.contains(.guide) { closeGuide() }
      guard path.count > oldValue.count, let page = path.last else { return }
      switch page {
      case .guide: openGuide()
      case .kinds: room.telemetry.event("roadmap_kinds", properties: ["step": "open", "door": kinds.door.rawValue])
      case .kind: break
      case .activity: room.activityOpened()
      }
    }
  }

  init(of open: RoadmapModel.OpenRoadmap, in room: RoadmapModel) {
    self.room = room
    tree = open.id
    seat = room.root.seat
    kinds = KindsSheet(from: .details, over: open.id, in: room)
    held = open.listed.title ?? ""
    name = held
  }

  // The roadmap, while the room has it open.
  var open: RoadmapModel.OpenRoadmap? {
    guard let shown = room.shown, shown.id == tree else { return nil }
    return shown
  }

  // The guide's draft holds the person's words, which nothing but Save or Discard lets go.
  var holdsWords: Bool { guide?.draft?.changed == true }

  // The name's field left, or its return key: a new name is written as the domain takes it, and an emptied field, or a name
  // the domain refuses, takes the old one back.
  func commitName() {
    let typed = RoadmapModel.name(typed: name)
    guard let open, !typed.isEmpty, typed != held,
          room.write(WriteRoadmap(tree: open.id, title: typed), as: "title").committed != nil else { return name = held }

    held = typed
    name = typed
    room.telemetry.event("roadmap_sheet", properties: ["step": "rename"])
  }

  // The room read the phone's copy anew.
  func follow() {
    guard room.root.seat == seat else { return room.details = nil }
    guide?.follow()
    guard let open else {
      if !holdsWords { room.details = nil }
      return
    }
    let title = open.listed.title ?? ""
    if name == held { name = title }
    held = title
  }

  // The close button, the sheet sent away or a link followed: words of the guide not saved are asked about first.
  func close() {
    if let guide, holdsWords { return guide.cancel() }
    commitName()
    path = []
    room.details = nil
  }

  // Guide: the open roadmap's own and those of the roadmaps above it, told with the view the sheet rose over and whether
  // guides from above apply here too.
  private func openGuide() {
    guard let open else { return }
    guide = GuideSheet(of: open, room: room)
    room.telemetry.event("roadmap_guide", properties: ["step": "open", "door": "details", "view": room.view(of: open).rawValue,
                                                       "above": open.guidesAbove.isEmpty ? "none" : "some"])
  }

  // The guide's page left: an unchanged draft goes with nothing written.
  private func closeGuide() {
    guide?.cancel()
    guide = nil
  }
}

extension RoadmapModel {
  // Roadmap Details, in the title menu.
  func openDetails() {
    guard owns, let shown else { return }
    details = DetailsSheet(of: shown, in: self)
    telemetry.event("roadmap_sheet", properties: ["step": "details"])
  }
}
