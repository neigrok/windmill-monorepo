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
      case new(filing: ListedRoadmap?), rename(String)
    }

    // Why the name typed last was not taken: another folder's, by the name it carries, no room for one more folder, or the
    // folder or the roadmap it was for gone before the room read so, which the next read answers.
    enum Refusal: Equatable {
      case taken(String), full, gone
    }

    var asks: Asks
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

  // A folder's delete as it was asked about: the folder, its name, the roadmaps it was shown with, how many steps elsewhere
  // open them, none where the phone could not count them, and whether one holds words not saved. The question's words and
  // what its answer writes are both read from here, whatever moves in or out while it stands.
  struct Deletion {
    var folder: String
    let name: String
    let place: RoadmapModel.Place
    let roadmaps: [String]
    let openers: Int?
    let words: Bool
  }

  unowned let room: RoadmapModel
  // The alert stands, and a name not taken waits for it to leave the screen before it is asked for again.
  var naming: Naming?
  @ObservationIgnored private var refused: Naming?
  var moving: Moving?
  // A folder's guide stands open in its sheet.
  var guide: GuideSheet?
  // Twins settle until a settling is refused or fails, which is not tried again while this account stays.
  @ObservationIgnored private var settles = true
  // The name each folder was last read under, by its id.
  @ObservationIgnored private var names: [String: String] = [:]

  init(in room: RoadmapModel) {
    self.room = room
  }

  // The folders as the list shows them, by name.
  var listed: [Folder] { room.account.folders.listed }

  func folder(_ id: String?) -> Folder? { folder(id, in: room.account.folders) }

  // The folder an id is read as. One another device merged into its twin is gone with nothing that says which took it but
  // the name the two shared, so it is read as the folder that holds that name.
  private func folder(_ id: String?, in folders: Folders) -> Folder? {
    folders.readAs(id) ?? id.flatMap { names[$0] }.flatMap(folders.named)
  }

  func roadmaps(in folder: Folder) -> [ListedRoadmap] {
    room.roadmaps.filter { $0.folder == folder.id }
  }

  // The folder's guide holds the person's words, which nothing but Save or Discard lets go.
  var holdsWords: Bool { guide?.draft?.changed == true }

  // The room read the phone's copy anew: whatever is held of a folder goes on with the folder it is read as now. Once there
  // is none, its rename ends and the room says why, and its guide's sheet goes unless that holds the person's words. A
  // roadmap gone is moved no more.
  func follow() {
    guide?.follow()
    if let guide, guide.standing == nil, !holdsWords { self.guide = nil }
    room.newRoadmap?.follow()

    if case .folder(var asked) = room.question, let standing = folder(asked.folder) {
      asked.folder = standing.id
      room.question = .folder(asked)
    }

    followNaming()
    followMoving()
    for folder in listed { names[folder.id] = folder.name }
  }

  // A question whose folder `folders` no longer holds closes, and answers so. It stands on the folder's row or its page, and
  // would be left on screen if that went first.
  func closeQuestion(reading folders: Folders) -> Bool {
    guard case .folder(let asked) = room.question, folder(asked.folder, in: folders) == nil else { return false }
    room.question = nil
    return true
  }

  private func followNaming() {
    guard let naming, case .rename(let renamed) = naming.asks else { return }
    if let standing = folder(renamed) {
      self.naming?.asks = .rename(standing.id)
    } else {
      self.naming = nil
      room.show(.folderGone)
      tell("gone", from: naming.place)
    }
  }

  // The Move sheet of a roadmap that is gone goes too. New Folder asked for on it keeps the words typed, with nothing left to
  // file, and the sheet stays under its alert until that ends.
  private func followMoving() {
    guard let moving else { return }
    if let standing = room.roadmaps.first(where: { $0.id.utf8.elementsEqual(moving.id.utf8) }) {
      self.moving = Moving(roadmap: standing)
    } else if naming == nil, refused == nil {
      self.moving = nil
    } else {
      naming?.asks = .new(filing: nil)
      refused?.asks = .new(filing: nil)
    }
  }

  func forgetAccount() {
    (naming, refused, moving, guide, settles, names) = (nil, nil, nil, nil, true, [:])
  }

  // New Folder, in + of All Roadmaps and in the Move sheet, which files its roadmap in the folder it makes.
  func nameNew(filing roadmap: ListedRoadmap? = nil, from place: RoadmapModel.Place) {
    naming = Naming(asks: .new(filing: roadmap), place: place)
    tell("new", from: place)
  }

  func rename(_ folder: Folder, from place: RoadmapModel.Place) {
    naming = Naming(asks: .rename(folder.id), place: place, name: folder.name)
  }

  // The alert has left the screen: a name not taken is asked for again, with the words typed.
  func namingClosed() {
    if let refused { (naming, self.refused) = (refused, nil) }
    followNaming()
    followMoving()
  }

  // Create or Rename, on a name that is not blank. On a name not taken the alert is left for the system to close, whose own
  // close would else follow the room's and end the one asked for again.
  func commitName() {
    guard var asked = naming, asked.names else { return }
    guard let refusal = write(asked) else { return naming = nil }

    asked.refusal = refusal
    refused = asked
    if refusal != .gone { tell("taken", from: asked.place) }
  }

  // The one write of a name; answers why where the domain refuses it and the name is to be asked for again.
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
      let written = room.write(ChangeFolder(folder: ID(RecordID(folder)), name: name), as: "changeFolder")
      if written.committed != nil { tell("rename", from: asked.place) }
      refused = written.refusal
    }

    switch refused {
    case .invalid(let violation) where violation.rule == RoadmapChecks.takenName:
      return .taken(room.account.folders.named(name)?.name ?? name)
    case .full: return .full
    case .gone: return .gone
    case .invalid, .taken, .tooLarge, .roadmapGone, .unreachable, .notARoot, .stepOpensARoadmap, .depthLimit, .other, nil: return nil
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

  // Delete Folder: one shown with no roadmap and no guide goes at once, and any other is asked about first.
  func askDelete(_ folder: Folder, from place: RoadmapModel.Place) {
    let held = roadmaps(in: folder)
    let asked = Deletion(folder: folder.id, name: folder.name, place: place, roadmaps: held.map(\.id), openers: openers(of: held),
                         words: held.contains { room.keepsWords(in: $0.id) })
    tell("ask", from: place, holding: held.count)
    guard !held.isEmpty || !TextSpec.isBlank(folder.guide) else { return delete(asked) }
    room.question = .folder(asked)
  }

  // Delete Folder Only: the folder and its guide go, and its roadmaps stay in none.
  func ungroup(_ asked: Deletion) {
    guard room.write(UngroupFolder(folder: ID(RecordID(asked.folder))), as: "ungroupFolder").committed != nil else { return }
    left(asked)
    tell("ungroup", from: asked.place, holding: asked.roadmaps.count)
  }

  // Delete N Roadmaps Too: the folder and the roadmaps the question counted, the open one among them, after which the room
  // opens the most recent roadmap left, as it does once the open roadmap alone is deleted. One the person was not asked about
  // stays, in none.
  func delete(_ asked: Deletion) {
    let deletion = DeleteFolder(folder: ID(RecordID(asked.folder)), roadmaps: asked.roadmaps.map { ID(RecordID($0)) })
    guard room.write(deletion, as: "deleteFolder").committed != nil else { return }
    left(asked)
    room.telemetry.event("roadmap_folder", properties: ["step": "delete", "door": asked.place.rawValue, "count": RoadmapModel.bucket(asked.roadmaps.count),
                                                        "openers": asked.openers.map { $0 == 0 ? "none" : "some" } ?? "unknown"])
  }

  // The folder's own page gives way to the list it was opened from.
  private func left(_ asked: Deletion) {
    if room.path.last == .folder(asked.folder) { room.path.removeLast() }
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
  // a roadmap still arriving may be filed in one. Nothing is shown of it, and a settling refused or failed is not tried again.
  func settleTwins() {
    guard settles, !room.account.folders.twins.isEmpty else { return }
    switch room.write(SettleFolderTwins(), as: "settleFolders") {
    case .committed, .unchanged, .overtaken: break
    case .refused, .failed: settles = false
    }
  }

  private func tell(_ step: String, from place: RoadmapModel.Place, holding count: Int? = nil) {
    var properties = ["step": step, "door": place.rawValue]
    properties["count"] = count.map(RoadmapModel.bucket)
    room.telemetry.event("roadmap_folder", properties: properties)
  }
}
