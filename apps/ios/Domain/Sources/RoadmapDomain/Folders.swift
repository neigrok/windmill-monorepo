import DomainKit
import SyncAPI
import SyncCore
import SyncSchema

// A folder of the person's roadmaps (roadmap-service.md §5.5): its name, and the guide every roadmap filed in it reads
// before its own. A root names the folder it is filed in (`RoadmapEntry.folder`), so a folder holds no list of its own.
public struct RoadmapFolder: ProductEntity, Writable, Removable {
  public static let type = Roadmap.Types.folder
  public static let scope = Roadmap.scope
  public static let heldRemoval = true

  public let id: ID<RoadmapFolder>
  public var name: String
  public var guide: String

  public init(id: ID<RoadmapFolder>, name: String, guide: String = Roadmap.Defaults.Folder.guide) {
    self.id = id
    self.name = name
    self.guide = guide
  }

  public init(_ r: Fields) throws(DecodeError) {
    self.init(id: ID(r.id), name: try r.string("name", default: ""), guide: try r.string("guide", default: Roadmap.Defaults.Folder.guide))
  }

  public var fields: [String: JSON] { ["name": .string(name), "guide": .string(guide)] }

  public static let checks: [Check<RoadmapFolder>] = [
    Check("name") { f, _ in f.name = try RoadmapSpecs.folderName.apply(f.name, at: "name") },
    Check("guide") { f, _ in f.guide = try RoadmapSpecs.folderGuide.apply(f.guide, at: "guide") },
  ]
}

// A `folder` record as the reads take it, present while alive.
public struct Folder: Sendable {
  public let id: String
  public let present: Bool
  public let born: Stamp
  public let name: String
  public let guide: String

  public init(id: String, present: Bool? = nil, born: Stamp? = nil, name: String, guide: String? = nil) {
    self.id = id
    self.present = present ?? true
    self.born = born ?? .unset
    self.name = name
    self.guide = guide ?? Roadmap.Defaults.Folder.guide
  }

  var key: ID<RoadmapFolder> { ID(RecordID(id)) }

  // What its name is compared by: without the white space around it, A to Z folded and no other letter.
  static func nameKey(_ name: String) -> [UInt8] {
    TextSpec.trimmed(name).utf8.map { (0x41...0x5A).contains($0) ? $0 | 0x20 : $0 }
  }
}

// The person's folders as they are read: the present ones, a deleted folder being none. Folders whose names collide are
// twins, made on two devices before either saw the other's, and read as one: the eldest, by birth and then id.
public struct Folders: Sendable {
  public struct Twins: Sendable {
    public let folder: String
    // The younger ones, in the order they were born.
    public let younger: [String]
  }

  // Each name's folders, the eldest first, by the key the name is compared by.
  let byName: [[UInt8]: [Folder]]
  // The same groups, by the id of each folder in them.
  let byId: ByText<[Folder]>

  public init(_ folders: [Folder] = []) {
    precondition(Set(folders.map { Array($0.id.utf8) }).count == folders.count, "Duplicate normalized folder identity")
    let eldestFirst = folders.filter(\.present).sorted { a, b in
      a.born != b.born ? a.born < b.born : a.id.utf8.lexicographicallyPrecedes(b.id.utf8)
    }
    byName = Dictionary(grouping: eldestFirst) { Folder.nameKey($0.name) }
    byId = ByText(uniqueKeysWithValues: byName.values.flatMap { group in group.map { (Array($0.id.utf8), group) } })
  }

  // The folders a device holds, from the engine's records of them.
  public init(reading records: [Record]) throws(DecodeError) {
    var folders: [Folder] = []
    for record in records {
      let folder = try RoadmapFolder(Fields(record))
      folders.append(Folder(id: folder.id.description, present: record.present, born: record.born, name: folder.name, guide: folder.guide))
    }
    self.init(folders)
  }

  // The folders read as one with `id`, the eldest first; none where it is deleted or not held.
  func group(_ id: String) -> [Folder] { byId[id] ?? [] }

  // The folder `id` is read as, nil where it is deleted, not held or names none.
  public func readAs(_ id: String?) -> Folder? { id.flatMap { group($0).first } }

  // The folder that holds a name, nil where it is free.
  public func named(_ name: String) -> Folder? { byName[Folder.nameKey(name)]?.first }

  // The folders as the person's list shows them: by name in byte order, then id.
  public var listed: [Folder] {
    byName.values.compactMap(\.first).sorted { a, b in
      if !a.name.utf8.elementsEqual(b.name.utf8) { return a.name.utf8.lexicographicallyPrecedes(b.name.utf8) }
      return a.id.utf8.lexicographicallyPrecedes(b.id.utf8)
    }
  }

  // Each listed folder that has twins.
  public var twins: [Twins] {
    listed.compactMap { folder in
      let younger = group(folder.id).dropFirst()
      return younger.isEmpty ? nil : Twins(folder: folder.id, younger: younger.map(\.id))
    }
  }

  // A name another folder holds is refused where the person writes it; `own` is the folder that may hold it already.
  func checkFree(_ name: String, besides own: ID<RoadmapFolder>? = nil) throws(Violation) {
    guard let holder = named(name), own.map({ !$0.description.utf8.elementsEqual(holder.id.utf8) }) ?? true else { return }
    throw Violation(rule: RoadmapChecks.takenName, path: "name", reason: .custom("taken"))
  }
}

extension Reader {
  // The folders the device draws, as they are read.
  func folders() throws -> Folders { try Folders(reading: repository(RoadmapFolder.self).records(in: .drawn)) }

  // A folder and its twins as the records an act writes, the eldest first; none where the device draws no such folder.
  func group(_ folder: ID<RoadmapFolder>, in folders: Folders) throws -> [RoadmapFolder] {
    try folders.group(folder.description).compactMap { try repository(RoadmapFolder.self).find($0.key, in: .drawn) }
  }
}

// A new folder under a minted id, its name without the white space around it, never blank and no other folder's. Where a
// root is named, it is filed in the folder in the same write, whatever folder it was in. It answers the folder and the
// folder that root was in, nil for none. Its Undo deletes the folder again while its own writes are all that changed it,
// which leaves the root in none; filing it back where it was is `FileRoadmap`'s.
public struct CreateFolder: ActAction {
  public struct Result: Sendable {
    public let folder: ID<RoadmapFolder>
    public let was: ID<RoadmapFolder>?
  }

  public typealias Loaded = (folders: Folders, roadmap: RoadmapEntry?, capacity: Capacity, moment: Moment)

  public let name: String
  public let guide: String
  public let filing: ID<RoadmapEntry>?

  public init(name: String, guide: String = Roadmap.Defaults.Folder.guide, filing: ID<RoadmapEntry>? = nil) {
    self.name = name
    self.guide = guide
    self.filing = filing
  }

  public func load(_ read: ActReader) throws -> Loaded {
    try read.inScope(RoadmapFolder.scope) { (account: Reader) throws -> Loaded in
      let roadmap = try filing.flatMap { try account.repository(RoadmapEntry.self).find($0, in: .drawn) }
      return (try account.folders(), roadmap, try account.repository(RoadmapFolder.self).capacity(), account.moment)
    }
  }

  public func decide(_ loaded: Loaded, ids: ActIDSource) throws(Violation) -> ActDecision<Result, RoadmapRefusal> {
    let id = ids.mint(RoadmapFolder.self)
    let folder = try Valid(RoadmapFolder(id: id, name: name, guide: guide), at: loaded.moment)
    if let filing {
      guard let roadmap = loaded.roadmap else { return .refuse(.gone(filing.ref, .predicted)) }
      guard roadmap.parent == nil else { return .refuse(.notARoot(Refused(Roadmap.Codes.notARoot, subject: filing.ref, path: .predicted))) }
    }
    try loaded.folders.checkFree(folder.value.name)
    if let full = loaded.capacity.refusal(growing: 1, subject: id.ref) { return .refuse(RoadmapRefusal(full)) }

    var plan = Plan()
    plan.create(folder)
    if let roadmap = loaded.roadmap { plan.update(try Valid(roadmap.filed(in: id), fields: ["folder"], at: loaded.moment)) }
    plan.undoBy(.createdRecord(restoreCommand: Roadmap.Commands.restore, record: .of(id)))
    return .write(plan, in: RoadmapFolder.scope, Result(folder: id, was: loaded.folders.readAs(loaded.roadmap?.folder?.description)?.key))
  }
}

// A folder's name or guide, as the folder the person sees: with twins, the name is written on every one of them, so they
// stay one folder, and the guide on the eldest, the one read. Each changed field is written alone; a folder the device does
// not draw is gone, and a name another folder holds is refused, while the folder's own in other capitals or spacing is
// not. Its Undo writes back what each field held, on every record it wrote.
public struct ChangeFolder: ActAction {
  public typealias Loaded = (folders: Folders, group: [RoadmapFolder], moment: Moment)

  public let folder: ID<RoadmapFolder>
  public let name: String?
  public let guide: String?

  public init(folder: ID<RoadmapFolder>, name: String? = nil, guide: String? = nil) {
    self.folder = folder
    self.name = name
    self.guide = guide
  }

  public func load(_ read: ActReader) throws -> Loaded {
    try read.inScope(RoadmapFolder.scope) { (account: Reader) throws -> Loaded in
      let folders = try account.folders()
      return (folders, try account.group(folder, in: folders), account.moment)
    }
  }

  public func decide(_ loaded: Loaded, ids: ActIDSource) throws(Violation) -> ActDecision<Void, RoadmapRefusal> {
    guard let eldest = loaded.group.first else { return .refuse(.gone(folder.ref, .predicted)) }

    var plan = Plan()
    for member in loaded.group {
      var changing = member
      var named: [String] = []
      if let name {
        changing.name = name
        named.append("name")
      }
      if let guide, member.id == eldest.id {
        changing.guide = guide
        named.append("guide")
      }
      let valid = try Valid(changing, fields: named, at: loaded.moment)
      let differing = valid.changed(from: member)
      let changed = named.filter(differing.contains)
      guard !changed.isEmpty else { continue }
      plan.update(valid, fields: changed)
      plan.undoBy(.restoring(member.id, fields: changed, by: Roadmap.Commands.restore))
    }
    guard !plan.isEmpty else { return .unchanged(()) }

    if let name { try loaded.folders.checkFree(name, besides: eldest.id) }
    return .write(plan, in: RoadmapFolder.scope, ())
  }
}

// Files a root in a folder, or takes it out of the one it is in (`folder` nil). A subtree is where its root is, so only a
// root is filed. A folder the device does not draw, deleted or never known, is gone; one deleted elsewhere that the device
// still draws takes the root, which reads as in none once that delete arrives. It answers the folder the root was in as
// the account reads it, nil for none: the `tree` record governs its roadmap, so no restore reaches its folder, and the
// filing back there is the Undo.
public struct FileRoadmap: ActAction {
  public typealias Loaded = (folders: Folders, roadmap: RoadmapEntry?, moment: Moment)

  public let roadmap: ID<RoadmapEntry>
  public let folder: ID<RoadmapFolder>?

  public init(roadmap: ID<RoadmapEntry>, folder: ID<RoadmapFolder>?) {
    self.roadmap = roadmap
    self.folder = folder
  }

  public func load(_ read: ActReader) throws -> Loaded {
    try read.inScope(RoadmapEntry.scope) { (account: Reader) throws -> Loaded in
      (try account.folders(), try account.repository(RoadmapEntry.self).find(roadmap, in: .drawn), account.moment)
    }
  }

  public func decide(_ loaded: Loaded, ids: ActIDSource) throws(Violation) -> ActDecision<ID<RoadmapFolder>?, RoadmapRefusal> {
    guard let entry = loaded.roadmap else { return .refuse(.gone(roadmap.ref, .predicted)) }
    guard entry.parent == nil else { return .refuse(.notARoot(Refused(Roadmap.Codes.notARoot, subject: roadmap.ref, path: .predicted))) }
    if let folder, loaded.folders.readAs(folder.description) == nil { return .refuse(.gone(folder.ref, .predicted)) }

    let was = loaded.folders.readAs(entry.folder?.description)?.key
    guard entry.folder != folder else { return .unchanged(was) }
    var plan = Plan()
    plan.update(try Valid(entry.filed(in: folder), fields: ["folder"], at: loaded.moment))
    return .write(plan, in: RoadmapEntry.scope, was)
  }
}

// Deletes a folder with its twins, held nine seconds, and permanent once the hold ends. In the same hold go exactly the
// roots the person's list shows in it, read with their tree scopes as the account reads them, in id order, each with what
// `RoadmapRemoval` reads for it, as `DeleteRoadmap` deletes it. A root the list does not show there, one that does not
// stand or one another device filed there that the device does not yet draw there, stays, and reads as in none once the
// folder is gone.
public struct DeleteFolder: ActAction {
  public struct Loaded {
    let group: [RoadmapFolder]
    let removal: RoadmapRemoval
  }

  public let folder: ID<RoadmapFolder>

  public init(folder: ID<RoadmapFolder>) {
    self.folder = folder
  }

  public func load(_ read: ActReader) throws -> Loaded {
    let (filed, listRead) = try read.inScope(RoadmapEntry.scope) { (account: Reader) throws -> ([(entry: Record, made: Bool)], Bool) in
      let group = try account.group(folder, in: account.folders()).map(\.id)
      let roadmaps = account.repository(RoadmapEntry.self)
      let filed = try roadmaps.all(in: .drawn).filter { $0.parent == nil && $0.folder.map(group.contains) == true }
      return (try filed.compactMap { root in try roadmaps.record(root.id, in: .drawn).map { ($0, try account.device(root.id.made) != nil) } },
              try account.firstPullComplete())
    }

    let trees = try filed.map { (root: (entry: Record, made: Bool)) throws -> RoadmapTree in
      let id = ID<RoadmapEntry>(root.entry.id)
      let tree = try read.inScope(id.tree) { (scope: Reader) throws in (records: try scope.records(in: .drawn), read: try scope.firstPullComplete()) }
      let overlay = try read.inScope(id.overlay) { (scope: Reader) throws in (records: try scope.records(in: .drawn), read: try scope.firstPullComplete()) }
      return try RoadmapTree(id: id, listed: root.entry, tree: tree.records, overlay: overlay.records, read: listRead && tree.read && overlay.read,
                             made: root.made)
    }
    let shown = RoadmapAccount(trees).list().map { ID<RoadmapEntry>(RecordID($0.id)) }.sorted()

    return try read.inScope(RoadmapFolder.scope) { (account: Reader) throws -> Loaded in
      Loaded(group: try account.group(folder, in: account.folders()), removal: try RoadmapRemoval(of: shown, in: account))
    }
  }

  public func decide(_ loaded: Loaded, ids: ActIDSource) -> ActDecision<Void, RoadmapRefusal> {
    guard !loaded.group.isEmpty else { return .unchanged(()) }
    var plan = Plan()
    for id in loaded.group.map(\.id).sorted() { plan.remove(id) }
    loaded.removal.write(to: &plan)
    return .write(plan, in: RoadmapFolder.scope, ())
  }
}

// Ungroups a folder: its death and its twins', and nothing else, held nine seconds as a delete is. Its roadmaps stay, read
// in no folder once it is gone; the folder's name and guide are what is lost.
public struct UngroupFolder: ActAction {
  public let folder: ID<RoadmapFolder>

  public init(folder: ID<RoadmapFolder>) {
    self.folder = folder
  }

  public func load(_ read: ActReader) throws -> [RoadmapFolder] {
    try read.inScope(RoadmapFolder.scope) { (account: Reader) throws -> [RoadmapFolder] in
      try account.group(folder, in: account.folders())
    }
  }

  public func decide(_ group: [RoadmapFolder], ids: ActIDSource) -> ActDecision<Void, RoadmapRefusal> {
    guard !group.isEmpty else { return .unchanged(()) }
    var plan = Plan()
    for id in group.map(\.id).sorted() { plan.remove(id) }
    return .write(plan, in: RoadmapFolder.scope, ())
  }
}

// Settles twins: for each folder that has them, files into it every root filed in a younger twin, gives it the guide of the
// eldest twin that has one where its own is empty, and writes each younger twin's death. Two devices that settle at once
// write the same values. The deaths are held as any folder's is, and the hold covers the act; it opts into no Undo.
public struct SettleFolderTwins: ActAction {
  public typealias Loaded = (groups: [[RoadmapFolder]], roots: [RoadmapEntry], moment: Moment)

  public init() {}

  public func load(_ read: ActReader) throws -> Loaded {
    try read.inScope(RoadmapFolder.scope) { (account: Reader) throws -> Loaded in
      let folders = try account.folders()
      let groups = try folders.twins.map { try account.group(ID(RecordID($0.folder)), in: folders) }
      return (groups, try account.repository(RoadmapEntry.self).all(in: .drawn).filter { $0.parent == nil }, account.moment)
    }
  }

  public func decide(_ loaded: Loaded, ids: ActIDSource) throws(Violation) -> ActDecision<Void, RoadmapRefusal> {
    var settled = Plan()
    var deaths = Plan()
    for group in loaded.groups {
      guard var eldest = group.first else { continue }
      let younger = group.dropFirst()

      for root in loaded.roots where younger.contains(where: { $0.id == root.folder }) {
        settled.update(try Valid(root.filed(in: eldest.id), fields: ["folder"], at: loaded.moment))
      }
      if eldest.guide.isEmpty, let guide = younger.map(\.guide).first(where: { !$0.isEmpty }) {
        eldest.guide = guide
        settled.update(try Valid(eldest, fields: ["guide"], at: loaded.moment))
      }
      for twin in younger { deaths.remove(twin.id) }
    }

    guard !deaths.isEmpty else { return .unchanged(()) }
    let segments = [settled, deaths].filter { !$0.isEmpty }.map { ScopedPlan(RoadmapFolder.scope, $0) }
    return .write(ActPlan(segments), ())
  }
}
