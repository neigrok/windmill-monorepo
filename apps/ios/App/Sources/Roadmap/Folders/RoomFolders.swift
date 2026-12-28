import Foundation
import Observation
import DomainKit
import RoadmapDomain
import SyncCore
import SyncObservation

// The person's folders in their own room (Roadmap · iOS FI.1 to FI.11), kept by the root's room as `Landed` is: the alert
// that names one, the sheet that moves a roadmap, a folder's guide, and each act on a folder, written through the room's
// write door. A folder is named once: a name another holds brings the alert back with the words typed and why.
@Observable @MainActor
final class RoomFolders {
  @ObservationIgnored private let _$observationRegistrar = DidSetRegistrar()
  // The alert that names a folder: a new one, with the roadmap that goes in it where Move asked for it, or one renamed.
  struct Naming {
    enum Asks {
      case new(filing: ListedRoadmap?), rename(Folder)
    }

    // Why the name typed last was not taken: another folder's, by the name it carries, or no room for one more folder.
    enum Refusal: Equatable {
      case taken(String), full
    }

    let asks: Asks
    let place: RoadmapModel.Place
    // The field holds no more of a name than the domain takes.
    var name = "" {
      didSet { if name != RoadmapSpecs.folderName.holding(name) { name = RoadmapSpecs.folderName.holding(name) } }
    }
    var refusal: Refusal?

    var names: Bool { !RoadmapModel.name(typed: name).isEmpty }
  }

  // The roadmap the Move sheet files.
  struct Moving: Identifiable {
    let roadmap: ListedRoadmap

    var id: String { roadmap.id }
  }

  unowned let room: RoadmapModel
  // The alert stands over the screen or the sheet it was asked on.
  var naming: Naming?
  var moving: Moving?
  // A folder's guide stands open in its sheet.
  var guide: GuideSheet?
  // Twins settle until a settling is not taken, which is not tried again while this account stays.
  @ObservationIgnored private var settles = true

  init(in room: RoadmapModel) {
    self.room = room
  }

  // The folders as the list shows them, by name.
  var listed: [Folder] { room.account.folders.listed }

  func folder(_ id: String?) -> Folder? { room.account.folders.readAs(id) }

  func roadmaps(in folder: Folder) -> [ListedRoadmap] {
    room.roadmaps.filter { $0.folder == folder.id }
  }

  // The folder's guide holds the person's words, which nothing but Save or Discard lets go.
  var holdsWords: Bool { guide?.draft?.changed == true }

  // The room read the phone's copy anew: a roadmap gone is moved no more, and a folder gone takes its guide's sheet with it
  // unless that holds the person's words.
  func follow() {
    if let moving {
      let standing = room.roadmaps.first { $0.id.utf8.elementsEqual(moving.id.utf8) }
      self.moving = standing.map(Moving.init)
    }
    guide?.follow()
    if let guide, guide.standing == nil, !holdsWords { self.guide = nil }
  }

  func forgetAccount() {
    (naming, moving, guide, settles) = (nil, nil, nil, true)
  }

  // New Folder, in + of All Roadmaps and in the Move sheet, which files its roadmap in the folder it makes.
  func nameNew(filing roadmap: ListedRoadmap? = nil, from place: RoadmapModel.Place) {
    naming = Naming(asks: .new(filing: roadmap), place: place)
    tell("new", from: place)
  }

  func rename(_ folder: Folder, from place: RoadmapModel.Place) {
    naming = Naming(asks: .rename(folder), place: place, name: folder.name)
  }

  // Create or Rename, on a name that is not blank. The system closes the alert with its button, so one that comes back is
  // asked for once this one has let go.
  func commitName() {
    guard var asked = naming else { return }
    naming = nil
    guard asked.names else { return }
    guard let refusal = write(asked) else { return }

    asked.refusal = refusal
    tell("taken", from: asked.place)
    Task { naming = asked }
  }

  // The one write of a name; answers why where the domain refuses it for a reason the person can mend.
  private func write(_ asked: Naming) -> Naming.Refusal? {
    let name = RoadmapModel.name(typed: asked.name)
    let refused: RoadmapRefusal?
    switch asked.asks {
    case .new(let roadmap):
      let written = room.write(CreateFolder(name: name, filing: roadmap.map { ID(RecordID($0.id)) }), as: "createFolder")
      if written.committed != nil {
        moving = nil
        tell("create", from: asked.place)
      }
      refused = written.refusal
    case .rename(let folder):
      let written = room.write(ChangeFolder(folder: ID(RecordID(folder.id)), name: name), as: "changeFolder")
      if written.committed != nil { tell("rename", from: asked.place) }
      refused = written.refusal
    }

    switch refused {
    case .invalid(let violation) where violation.rule == RoadmapChecks.takenName:
      return .taken(room.account.folders.named(name)?.name ?? name)
    case .full: return .full
    case .invalid, .gone, .taken, .tooLarge, .roadmapGone, .unreachable, .notARoot, .stepOpensARoadmap, .depthLimit, .other, nil: return nil
    }
  }

  func move(_ roadmap: ListedRoadmap) {
    moving = Moving(roadmap: roadmap)
  }

  // A folder, or none, chosen in the Move sheet or in Roadmap Details: written at once, and the sheet goes.
  func file(_ roadmap: ListedRoadmap, in folder: String?, from place: RoadmapModel.Place) {
    moving = nil
    guard room.write(FileRoadmap(roadmap: ID(RecordID(roadmap.id)), folder: folder.map { ID(RecordID($0)) }), as: "fileRoadmap").committed != nil else {
      return
    }
    room.telemetry.event("roadmap_folder", properties: ["step": "move", "door": place.rawValue, "place": folder == nil ? "none" : "folder"])
  }

  func openGuide(of folder: Folder, from place: RoadmapModel.Place) {
    guide = GuideSheet(of: .folder(ID(RecordID(folder.id))), in: room)
    guide?.tell(["step": "open", "door": place.rawValue])
  }

  // The guide's close button, its sheet sent away or a link followed: words not saved are asked about first.
  func closeGuide() {
    guard holdsWords else { return guide = nil }
    guide?.cancel()
  }

  // Delete Folder: one that holds no roadmap and no guide goes at once, and any other is asked about first.
  func askDelete(_ folder: Folder, from place: RoadmapModel.Place) {
    tell("ask", from: place, holding: roadmaps(in: folder).count)
    guard !roadmaps(in: folder).isEmpty || !TextSpec.isBlank(folder.guide) else { return delete(folder, from: place) }
    room.question = .folder(folder, from: place)
  }

  // Delete Folder Only: the folder and its guide go, and its roadmaps stay in none.
  func ungroup(_ folder: Folder, from place: RoadmapModel.Place) {
    let held = roadmaps(in: folder).count
    guard room.write(UngroupFolder(folder: ID(RecordID(folder.id))), as: "ungroupFolder").committed != nil else { return }
    left(folder)
    tell("ungroup", from: place, holding: held)
  }

  // Delete N Roadmaps Too: the folder and every roadmap in it, the open one among them, after which the room opens the most
  // recent roadmap left, as it does once the open roadmap alone is deleted.
  func delete(_ folder: Folder, from place: RoadmapModel.Place) {
    let going = roadmaps(in: folder)
    let openers = openers(of: going)
    guard room.write(DeleteFolder(folder: ID(RecordID(folder.id))), as: "deleteFolder").committed != nil else { return }
    left(folder)
    room.telemetry.event("roadmap_folder", properties: ["step": "delete", "door": place.rawValue, "count": RoadmapModel.bucket(going.count),
                                                        "openers": openers.map { $0 == 0 ? "none" : "some" } ?? "unknown"])
  }

  // The folder's own page gives way to the list it was opened from.
  private func left(_ folder: Folder) {
    if room.path.last == .folder(folder.id) { room.path.removeLast() }
  }

  // The steps of the person's other roadmaps that open one of these, or one under it, and go with it. None until the phone
  // has read every roadmap of theirs, as a roadmap's own delete counts them.
  func openers(of roadmaps: [ListedRoadmap]) -> Int? {
    guard room.readsEveryRoadmap else { return nil }
    let account = room.account
    let going = Set(roadmaps.map { Array($0.id.utf8) })
    let holders = roadmaps.flatMap { account.openers(of: $0.id) }.filter { holder in
      !going.contains(Array((account.location(of: holder.tree).place?.root ?? holder.tree).utf8))
    }
    return holders.reduce(0) { $0 + $1.steps.count }
  }

  // Folders two devices made under one name read as one already; the younger go once the phone has read the whole list, as
  // a roadmap still arriving may be filed in one. Nothing is shown of it, and one that was not taken is not tried again.
  func settleTwins() {
    guard settles, !room.account.folders.twins.isEmpty else { return }
    settles = room.write(SettleFolderTwins(), as: "settleFolders").committed != nil
  }

  private func tell(_ step: String, from place: RoadmapModel.Place, holding count: Int? = nil) {
    var properties = ["step": step, "door": place.rawValue]
    properties["count"] = count.map(RoadmapModel.bucket)
    room.telemetry.event("roadmap_folder", properties: properties)
  }
}
