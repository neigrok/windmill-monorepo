import DomainKit
import SyncAPI
import SyncCore
import SyncSchema

// A roadmap's entry in the person's list: the `tree` record that governs its scope. The client writes its birth, the
// folder a root is filed in and its death; its place under a step is the server's.
public struct RoadmapEntry: ProductEntity, Writable, Removable {
  public static let type = Roadmap.Types.tree
  public static let scope = Roadmap.scope
  public static let heldRemoval = true

  // Where a subtree sits: the step of another roadmap that owns it, as its entry and its meta both name it.
  public struct Parent: Equatable, Sendable {
    public let tree: ID<RoadmapEntry>
    public let step: ID<RoadmapStep>

    public init(tree: ID<RoadmapEntry>, step: ID<RoadmapStep>) {
      self.tree = tree
      self.step = step
    }

    // Nil for a root, whose register is unset or holds null.
    init?(_ place: JSON?) {
      guard case .string(let tree)? = place?["tree"], case .string(let step)? = place?["step"] else { return nil }
      self.init(tree: ID(RecordID(tree)), step: ID(RecordID(step)))
    }

    var json: JSON { ["tree": tree.json, "step": step.json] }
  }

  public let id: ID<RoadmapEntry>
  public let parent: Parent?
  // Read for a root alone: a subtree is where its root is.
  public private(set) var folder: ID<RoadmapFolder>?
  // A birth in no folder writes no field, so its folder is the registry's null until a filing writes it.
  private let isBirth: Bool

  private init(id: ID<RoadmapEntry>, parent: Parent?, folder: ID<RoadmapFolder>?, isBirth: Bool) {
    self.id = id
    self.parent = parent
    self.folder = folder
    self.isBirth = isBirth
  }

  // A new root, filed in a folder or in none.
  public init(bornAs id: ID<RoadmapEntry>, in folder: ID<RoadmapFolder>? = nil) {
    self.init(id: id, parent: nil, folder: folder, isBirth: true)
  }

  public init(_ r: Fields) throws(DecodeError) {
    self.init(id: ID(r.id), parent: Parent(r.json("parent")), folder: try r.optionalRef("folder", RoadmapFolder.self), isBirth: false)
  }

  func filed(in folder: ID<RoadmapFolder>?) -> RoadmapEntry {
    RoadmapEntry(id: id, parent: parent, folder: folder, isBirth: false)
  }

  public var fields: [String: JSON] { isBirth && folder == nil ? [:] : ["folder": folder?.json ?? .null] }

  public static let checks: [Check<RoadmapEntry>] = [
    Check("folder") { r, _ in r.folder = try RoadmapSpecs.folder.apply(r.folder?.description, at: "folder").map { ID(RecordID($0)) } },
  ]
}

extension ID where E == RoadmapEntry {
  // The scope the entry governs: the roadmap's meta, steps, links and kinds.
  public var tree: ScopeRef { .tree(description) }
  // The person's own overlay of the roadmap: their marks, and the owner's pointers and workspace.
  public var overlay: ScopeRef { .overlay(description) }
  // The key of the device's row saying it made the roadmap, which its create writes and `RoadmapTree` reads.
  public var made: String { "made:\(description)" }
}

extension Reader {
  // The roadmaps `roots` and every subtree under them, the nearest first, as the account's list draws them.
  func withSubtrees(_ roots: [ID<RoadmapEntry>]) throws -> [ID<RoadmapEntry>] {
    let roadmaps = try repository(RoadmapEntry.self).all(in: .drawn)
    var under = roots
    var next = 0
    while next < under.count {
      for each in roadmaps where each.parent?.tree == under[next] && !under.contains(each.id) { under.append(each.id) }
      next += 1
    }
    return under
  }
}

extension RoadmapEntry {
  // Engine §7.7 write map step 1's keys for roadmap: a subtree the server joined to the one another device planted under the
  // same step first. The device's note of what it added there, the drafts of its steps and what was typed to Coach about it
  // follow to the joined subtree, where the steps went, and where a row of the joined subtree stands already the two become
  // one (`mergeDeviceRow`), so the device still tells of each step it added and keeps each draft; its row saying it made the
  // subtree goes, as this device did not make the joined one and reads it as read only once it has pulled it.
  public static let renameDeviceKey: DeviceKeyRename = { product, key, type, from, to in
    guard product == "roadmap", type == Self.type else { return key }
    let minted = ID<RoadmapEntry>(from), joined = ID<RoadmapEntry>(to)
    if key == minted.made { return nil }
    if key == StepDrafts.key(of: minted) { return StepDrafts.key(of: joined) }
    if key == ChatDrafts.key(of: minted) { return ChatDrafts.key(of: joined) }
    return key == LandingNote.key(of: minted) ? LandingNote.key(of: joined) : key
  }

  // Two rows under one key become one: of two drafts neither loses a word, those of the row that stood there first.
  public static let mergeDeviceRow: DeviceRowMerge = { product, key, kept, moved in
    guard product == "roadmap" else { return kept }
    if key.hasPrefix(StepDrafts.keyPrefix) { return StepDrafts(row: kept).joining(StepDrafts(row: moved)).json ?? kept }
    if key.hasPrefix(ChatDrafts.keyPrefix) { return ChatDrafts(row: kept).joining(ChatDrafts(row: moved)).json ?? kept }
    guard key.hasPrefix(LandingNote.keyPrefix) else { return kept }
    let note = LandingNote(row: moved)
    return LandingNote(row: kept).adding(nodes: note.nodes, edges: note.edges, revived: note.revived, names: note.names).json
  }

  // Engine §7.10 Add: the rows written signed out join the account's, each of the two under one key as `mergeDeviceRow` joins
  // them. It always answers, so no draft stops a sign-in.
  public static let adoptDeviceRows: DeviceRowAdoption = { product, incoming, kept in
    guard product == "roadmap" else { return nil }
    return incoming.members.reduce(into: kept) { rows, row in
      rows[row.key] = kept[row.key].map { mergeDeviceRow(product, row.key, $0, row.value) } ?? row.value
    }
  }

  // The words of two drafts of one text: those that stood first, and the other's after a blank line; one of them where they
  // are equal.
  static func joinedWords(_ first: String, _ after: String) -> String {
    if TextSpec.isBlank(first) || first == after { return after }
    return TextSpec.isBlank(after) ? first : "\(first)\n\n\(after)"
  }

  // The device's rows that hold words a person has not confirmed, of a step or to Coach: a sign-out counts each and asks
  // before it discards them.
  public static let pendingWork = DeviceRowSelection(prefixes: [
    DeviceRowKey("roadmap", StepDrafts.keyPrefix), DeviceRowKey("roadmap", ChatDrafts.keyPrefix),
  ])

  // The words the device's Applies replaced end with the account's sign-out, whatever the person keeps of the unsent work.
  public static let endsWithSignOut = DeviceRowSelection(prefixes: [DeviceRowKey("roadmap", ReplacedWords.keyPrefix)])
}

// A roadmap's own words and a root's visibility, the singleton of its tree scope. Its place, its reach, whether its guide
// is inherited and the roadmap a fork was copied from are the server's.
public struct RoadmapMeta: Writable {
  public static let type = Roadmap.Types.meta
  public static let singleton = ID<RoadmapMeta>("meta")

  public var id: ID<RoadmapMeta> { RoadmapMeta.singleton }
  public var title: String
  public var guide: String
  public var visibility: String
  public let guideInherited: Bool
  // Unset on a root, which is its own.
  public let root: ID<RoadmapEntry>?
  public let parent: RoadmapEntry.Parent?
  public let depth: Int
  public let reach: String
  // Unset on a roadmap that is no fork.
  public let forkedFrom: ID<RoadmapEntry>?

  public init(title: String = Roadmap.Defaults.Meta.title, guide: String = Roadmap.Defaults.Meta.guide,
              visibility: String = Roadmap.Defaults.Meta.visibility, guideInherited: Bool = Roadmap.Defaults.Meta.guideInherited,
              root: ID<RoadmapEntry>? = nil, parent: RoadmapEntry.Parent? = nil, depth: Int = Roadmap.Defaults.Meta.depth,
              reach: String = Roadmap.Defaults.Meta.reach, forkedFrom: ID<RoadmapEntry>? = nil) {
    self.title = title
    self.guide = guide
    self.visibility = visibility
    self.guideInherited = guideInherited
    self.root = root
    self.parent = parent
    self.depth = depth
    self.reach = reach
    self.forkedFrom = forkedFrom
  }

  public init(_ r: Fields) throws(DecodeError) {
    self.init(title: try r.string("title", default: Roadmap.Defaults.Meta.title), guide: try r.string("guide", default: Roadmap.Defaults.Meta.guide),
              visibility: try r.string("visibility", default: Roadmap.Defaults.Meta.visibility),
              guideInherited: try r.bool("guideInherited", default: Roadmap.Defaults.Meta.guideInherited),
              root: try r.optionalRef("root", RoadmapEntry.self), parent: RoadmapEntry.Parent(r.json("parent")),
              depth: try r.optionalInt("depth") ?? Roadmap.Defaults.Meta.depth, reach: try r.string("reach", default: Roadmap.Defaults.Meta.reach),
              forkedFrom: try r.optionalRef("forkedFrom", RoadmapEntry.self))
  }

  public var fields: [String: JSON] { ["title": .string(title), "guide": .string(guide), "visibility": .string(visibility)] }

  public static let checks: [Check<RoadmapMeta>] = [
    Check("title") { m, _ in m.title = try RoadmapSpecs.title.apply(m.title, at: "title") },
    Check("guide") { m, _ in m.guide = try RoadmapSpecs.guide.apply(m.guide, at: "guide") },
    Check("visibility") { m, _ in m.visibility = try RoadmapSpecs.visibility.apply(m.visibility, at: "visibility") },
  ]
}

// A record of a roadmap as the engine's readers hand it over: the entity it holds, and whether it is present.
extension Record {
  func holds<E: Entity>(_ entity: E.Type) -> Bool { type.utf8.elementsEqual(E.type.utf8) }
  var present: Bool { life?.isAlive == true }
}

extension RoadmapTree {
  // One roadmap as a device's replica holds it, from the engine's records as `drawn` folds them, visible or not: a
  // reader's `records(in: .drawn)`, or the room's views of every record. `tree` is every record of its tree scope: its
  // steps and links, absent ones kept, its meta, with the roadmap a fork was copied from, and its kinds. `overlay` is
  // every record of its owner's overlay, for the marks and pointers, nil where the reader takes none (a roadmap someone
  // else owns). `listed` is its entry in the person's own list, nil where it is not theirs: it says whether the roadmap
  // is present, where it sits and the folder it is filed in, and without it the meta says where. `read` says the device
  // holds the server's whole copy: the first pull of every scope it is read through has ended. Before that it is read
  // only where the device holds records of it and the device made it: it notes the roadmaps it made (`made`, its
  // `made:<tree>` row), or the server has sent none of the records it holds, nor of its overlay (none carries the
  // server's `ru`). A roadmap the device made reads as read while each of its scopes boots, whatever order they boot in;
  // of any other, a pull under way leaves it unread, whatever it has brought. A subtree's date and a pointer's order are
  // the stamps of the registers that hold them. §5 Dates: the server has received a mark once no queued entry still
  // changes its record (`isPending`), and its time is the record's `ru`; a mark an entry still changes is the device's,
  // timed by its register's stamp. A roadmap was last changed when the server last received a record of it: the newest
  // `ru` among its entry, its tree scope's records and its overlay's; and it was last stamped at the time of the newest
  // engine stamp among them as the device holds them, which orders a roadmap no server has received.
  public init(id: ID<RoadmapEntry>, listed: Record?, tree: [Record], overlay: [Record]?, read: Bool = true, made: Bool = false) throws(DecodeError) {
    try self.init(id: id, listed: listed, scope: TreeScope(tree), overlay: overlay, read: read, made: made)
  }

  // The roadmap over a tree scope read before, as `init(id:listed:tree:overlay:read:made:)` reads it from that scope's records.
  public init(id: ID<RoadmapEntry>, listed: Record?, scope: TreeScope, overlay: [Record]?, read: Bool = true, made: Bool = false) throws(DecodeError) {
    let overlaid = overlay ?? []
    var marks: [Mark] = []
    var pointers: [Pointer] = []
    for record in overlaid {
      if record.holds(StepMark.self) {
        let mark = try StepMark(Fields(record))
        let stamp = record.stamps["mark"]
        let received = record.isPending ? nil : record.ru.map(Instant.init(ms:))
        marks.append(Mark(node: mark.id.description, status: mark.status, outOfOrder: mark.outOfOrder, recordedAt: received,
                          deviceAt: stamp.map { Instant(ms: $0.ms) }, stamp: stamp))
      }
      if record.holds(StepPointer.self) {
        let pointer = try StepPointer(Fields(record))
        pointers.append(Pointer(node: pointer.id.description, present: record.present, opens: pointer.opens?.description ?? "",
                                setAt: record.stamps["opens"]))
      }
    }
    let entry: RoadmapEntry?
    if let listed { entry = try RoadmapEntry(Fields(listed)) } else { entry = nil }
    let place = entry == nil ? scope.meta?.parent : entry?.parent
    let received = ([listed?.ru, scope.received] + overlaid.map(\.ru)).compactMap { $0 }.max()
    let stamped = [TreeScope.newestStamp(of: [listed].compactMap { $0 } + overlaid), scope.stamped].compactMap { $0 }.max()
    let madeHere = !scope.isEmpty && (made || scope.unreceived && overlaid.allSatisfy { $0.ru == nil })
    let metadata = scope.meta.map { (meta: RoadmapMeta) -> Metadata in
      Metadata(title: meta.title, guide: meta.guide, guideInherited: meta.guideInherited, root: (meta.root ?? id).description, depth: meta.depth,
               visibility: meta.visibility, reach: meta.reach, forkedFrom: meta.forkedFrom?.description)
    }
    self.init(id: id.description, present: listed.map { $0.life?.isAlive == true } ?? true, read: read || madeHere ? .loaded : .unread,
              own: listed != nil, updatedAt: received.map(Instant.init(ms:)), stampedAt: stamped.map { Instant(ms: $0.ms) },
              parent: place.map { Parent(tree: $0.tree.description, step: $0.step.description) }, folder: entry?.folder?.description, meta: metadata,
              structure: scope.structure, marks: marks, pointers: pointers)
  }

  // A roadmap's tree scope as the domain reads it from the engine's records: its meta, its structure, the newest time the
  // server received one of them and the newest stamp the device holds of them, and each record beside what the domain
  // read of it. It stands while those records do, so a change of the owner's overlay alone reads the roadmap again over
  // it, decoding, sorting and indexing none of them; and a scope read again over it decodes only the records that changed.
  public struct TreeScope: Sendable {
    // What the domain reads of one record of the scope.
    enum Part: Sendable {
      case meta(RoadmapMeta), step(Step), link(Edge), kind(Kind), other
    }

    let meta: RoadmapMeta?
    let structure: Structure
    let received: Int64?
    let stamped: Stamp?
    let isEmpty: Bool
    // None of its records carries the server's `ru`.
    let unreceived: Bool
    // Its records in the order they came, and what the domain read of each, at the same place.
    let records: [Record]
    let parts: [Part]

    // `held` is the same scope read from records before: a record that stands as it read it is not decoded again. The
    // views hand over the records a change left alone as they were, in their places, so while the scope holds as many
    // records as before each is compared with the one at its place, and otherwise found by its key.
    public init(_ tree: [Record], over held: TreeScope? = nil) throws(DecodeError) {
      let placed = held?.records.count == tree.count
      var kept: [RecordKey: Int] = [:]
      if let held, !placed {
        kept = Dictionary(held.records.enumerated().map { (RecordKey($0.element.type, $0.element.id), $0.offset) }) { first, _ in first }
      }
      var parts: [Part] = []
      parts.reserveCapacity(tree.count)
      var meta: RoadmapMeta?
      var nodes: [Step] = []
      var edges: [Edge] = []
      var kinds: [Kind] = []
      for (place, record) in tree.enumerated() {
        let before = placed ? place : kept[RecordKey(record.type, record.id)]
        let part: Part
        if let held, let before, held.records[before] == record { part = held.parts[before] } else { part = try Self.part(of: record) }
        parts.append(part)
        switch part {
        case .meta(let read): meta = read
        case .step(let step): nodes.append(step)
        case .link(let edge): edges.append(edge)
        case .kind(let kind): kinds.append(kind)
        case .other: break
        }
      }
      self.meta = meta
      structure = Structure(nodes: nodes, edges: edges, kinds: kinds)
      received = tree.compactMap(\.ru).max()
      stamped = Self.newestStamp(of: tree)
      isEmpty = tree.isEmpty
      unreceived = tree.allSatisfy { $0.ru == nil }
      records = tree
      self.parts = parts
    }

    // What the domain reads of a record: the roadmap's meta, a step, a link or a kind.
    static func part(of record: Record) throws(DecodeError) -> Part {
      if record.holds(RoadmapMeta.self), record.id == RoadmapMeta.singleton.record { return .meta(try RoadmapMeta(Fields(record))) }
      if record.holds(RoadmapStep.self) {
        let step = try RoadmapStep(Fields(record))
        return .step(Step(id: step.id.description, present: record.present, born: record.born, rc: record.rc.map(Instant.init(ms:)),
                          ru: record.ru.map(Instant.init(ms:)), label: step.label, icon: step.icon, color: step.color, ord: step.ord,
                          status: step.status, description: step.description, links: step.links, branch: step.branch?.description,
                          branchStamp: record.stamps["branch"]))
      }
      if record.holds(RoadmapLink.self) {
        let link = try RoadmapLink(Fields(record))
        return .link(Edge(from: link.from.description, to: link.to.description, present: record.present))
      }
      if record.holds(RoadmapKind.self) {
        let kind = try RoadmapKind(Fields(record))
        return .kind(Kind(id: kind.id.description, present: record.present, born: record.born, hue: kind.hue, label: kind.label,
                          description: kind.description, ord: kind.ord))
      }
      return .other
    }

    // The newest engine stamp among records: each one's birth's, its life's and every register's.
    static func newestStamp(of records: [Record]) -> Stamp? {
      var newest: Stamp?
      func take(_ stamp: Stamp?) {
        guard let stamp, newest.map({ stamp > $0 }) ?? true else { return }
        newest = stamp
      }
      for record in records {
        take(record.born)
        take(record.life?.stamp)
        for stamp in record.stamps.values { take(stamp) }
      }
      return newest
    }
  }
}

// §5 Create a roadmap: its entry, then its tree scope with the title, its kinds and the first steps, in chunks when the
// steps are many. Its kinds are the genesis kinds, or a legend of its own in its order, each checked as a kind made is
// and none wearing a hue a kind before it wears. It may be born filed in a folder; one the device does not draw is gone.
// The device notes that it made the roadmap in its `made:<tree>` row, which `RoadmapTree` reads. The engine drops the
// tree's intents when the entry is refused. Its Undo is `roadmap.undoCreateRoadmap`, while the entry, the tree and the
// owner's overlay of it are as it left them; each tree segment is journaled as that Undo's evidence, so its receipts
// prove the tree unchanged.
public struct CreateRoadmap: ActAction {
  public struct Result: Sendable {
    public let tree: ID<RoadmapEntry>
    // Each planted step's id by its key, in the order the gesture brought them.
    public let steps: [(key: String, id: ID<RoadmapStep>)]
  }

  public let title: String
  public let steps: ImportedSteps
  // Its own legend, nil for the genesis kinds.
  public let kinds: [NewKind]?
  // The folder it is born in, nil for none.
  public let folder: ID<RoadmapFolder>?

  public init(title: String, steps: ImportedSteps = ImportedSteps(), kinds: [NewKind]? = nil, folder: ID<RoadmapFolder>? = nil) {
    self.title = title
    self.steps = steps
    self.kinds = kinds
    self.folder = folder
  }

  // The same creation, born in a folder.
  public func filed(in folder: ID<RoadmapFolder>?) -> CreateRoadmap {
    CreateRoadmap(title: title, steps: steps, kinds: kinds, folder: folder)
  }

  // The entry's scope is borrowed for the id the decision mints in it.
  public func load(_ read: ActReader) throws -> (folders: Folders, moment: Moment) {
    try read.inScope(RoadmapEntry.scope) { (account: Reader) throws -> (folders: Folders, moment: Moment) in (try account.folders(), account.moment) }
  }

  public func decide(_ loaded: (folders: Folders, moment: Moment), ids: ActIDSource) throws(Violation) -> ActDecision<Result, RoadmapRefusal> {
    let moment = loaded.moment
    let words = try Valid(RoadmapMeta(title: title), fields: ["title"], at: moment)
    if let folder, loaded.folders.readAs(folder.description) == nil { return .refuse(.gone(folder.ref, .predicted)) }
    let tree = ids.mint(RoadmapEntry.self)
    var legend: [Valid<RoadmapKind>] = []
    if let kinds {
      for (place, kind) in kinds.enumerated() {
        let id = ids.mint(RoadmapKind.self, inScope: tree.tree)
        if kinds[..<place].contains(where: { $0.hue.utf8.elementsEqual(kind.hue.utf8) }) {
          throw Violation(rule: RoadmapChecks.wornHue, path: Path("kinds") + place + "hue", reason: .custom("worn"))
        }
        do throws(Violation) {
          legend.append(try Valid(RoadmapKind(id: id, hue: kind.hue, label: kind.label, description: kind.description, ord: "a\(place)"), at: moment))
        } catch {
          throw error.at(Path("kinds") + place)
        }
      }
    } else {
      for kind in RoadmapRules.genesisKinds { legend.append(try Valid(kind, at: moment)) }
    }
    let imported = try StepsImport(steps, into: RoadmapTree(id: tree.description, meta: nil), under: nil, in: tree.tree, at: moment, ids: ids)
    var entry = Plan()
    entry.create(try Valid(RoadmapEntry(bornAs: tree, in: folder), at: moment))
    entry.device(tree.made, [:])
    entry.undoBy(.command(Roadmap.Commands.undoCreateRoadmap, input: ["tree": tree.json], unchangedCreatedRecords: [.of(tree)],
                          unchangedCreatedScopes: [tree.tree]))
    var segments = [ScopedPlan(RoadmapEntry.scope, entry)]
    for (index, chunk) in imported.units.chunked(reserving: 1 + legend.count).enumerated() {
      var plan = Plan()
      if index == 0 {
        plan.create(words, fields: ["title"])
        for kind in legend { plan.create(kind) }
      }
      for unit in chunk { unit.write(to: &plan, undoable: false) }
      plan.evidenceForUndo()
      segments.append(ScopedPlan(tree.tree, plan))
    }
    return .write(ActPlan(segments), Result(tree: tree, steps: imported.ids))
  }
}

// What deleting roots takes with them, as the device draws the account: every subtree under them, which goes with the step
// that owns it. The device's rows of each, its notes (§6) and that it made it, go at once, and an Undo within the hold does
// not bring them back. Roadmap Coach §9: the conversations about any of them, and the proposals about them, go in the same
// hold; the server's rule takes their messages and write fates. The photos those conversations kept on this device go at
// once, as the notes do. A Coach record this build cannot read names no roadmap it can tell, so the delete leaves it to the
// server's rule (engine A.1) and goes on.
struct RoadmapRemoval {
  let roots: [ID<RoadmapEntry>]
  // The device's rows of each root and of each subtree under it, tree by tree: its note, that it made it, and the drafts of
  // its steps and to Coach; and then those of the words its applied proposals replaced.
  let rows: [String]
  // The drawn Coach records about any of them, in id order.
  let conversations: [ID<CoachThread>]
  let messages: [CoachMessage]
  let proposals: [ID<CoachProposal>]

  init(of roots: [ID<RoadmapEntry>], in account: Reader) throws {
    let under = try account.withSubtrees(roots)
    let trees = Set(under.map(\.record.description))
    conversations = try account.repository(CoachThread.self).records(in: .drawn).filter(\.isVisible)
      .compactMap { try? CoachThread(Fields($0)) }.filter { $0.treeId.map(trees.contains) ?? false }.map(\.id).sorted()
    messages = try conversations.flatMap { try account.repository(CoachMessage.self).children(of: $0, via: "threadId", in: .stored) }
    proposals = try account.repository(CoachProposal.self).records(in: .drawn).filter(\.isVisible)
      .compactMap { try? CoachProposal(Fields($0)) }.filter { $0.treeId.map(trees.contains) ?? false }.map(\.id).sorted()

    let photos = try under.flatMap { try ChatDrafts(of: $0, in: account).pictures }
    let keys = under.flatMap { [LandingNote.key(of: $0), $0.made, StepDrafts.key(of: $0), ChatDrafts.key(of: $0)] }
      + proposals.map(ReplacedWords.key(of:)) + photos
    rows = try keys.filter { try account.device($0) != nil }
    self.roots = roots
  }

  // Each root's death, then each conversation's and proposal's, and the device's rows and photos let go.
  func write(to plan: inout Plan) {
    for root in roots { plan.remove(root) }
    for conversation in conversations { plan.remove(conversation) }
    for proposal in proposals { plan.remove(proposal) }
    for row in rows { plan.device(row, nil) }
    plan.forgetPictures(of: messages)
  }
}

// §5 Delete a roadmap with all that goes with it: held nine seconds, and permanent once the hold ends (R-7). A subtree goes
// with the step that owns it, so only a root's entry is deleted here.
public struct DeleteRoadmap: ActAction {
  public struct Loaded {
    let roadmap: RoadmapEntry?
    let removal: RoadmapRemoval
  }

  public let tree: ID<RoadmapEntry>

  public init(tree: ID<RoadmapEntry>) {
    self.tree = tree
  }

  public func load(_ read: ActReader) throws -> Loaded {
    try read.inScope(RoadmapEntry.scope) { (account: Reader) throws -> Loaded in
      Loaded(roadmap: try account.repository(RoadmapEntry.self).find(tree, in: .drawn), removal: try RoadmapRemoval(of: [tree], in: account))
    }
  }

  public func decide(_ loaded: Loaded, ids: ActIDSource) -> ActDecision<Void, RoadmapRefusal> {
    guard let roadmap = loaded.roadmap else { return .unchanged(()) }
    guard roadmap.parent == nil else {
      return .refuse(.notARoot(Refused(Roadmap.Codes.notARoot, subject: tree.ref, path: .predicted)))
    }
    var plan = Plan()
    loaded.removal.write(to: &plan)
    return .write(plan, in: RoadmapEntry.scope, ())
  }
}

// A roadmap's title or guide, written in its tree scope.
public struct WriteRoadmap: ActAction {
  public let tree: ID<RoadmapEntry>
  public let title: String?
  public let guide: String?

  public init(tree: ID<RoadmapEntry>, title: String? = nil, guide: String? = nil) {
    self.tree = tree
    self.title = title
    self.guide = guide
  }

  public func load(_ read: ActReader) throws -> (meta: RoadmapMeta, moment: Moment) {
    try read.inScope(tree.tree) { (scope: Reader) throws -> (meta: RoadmapMeta, moment: Moment) in
      (try scope.repository(RoadmapMeta.self).find(RoadmapMeta.singleton, in: .drawn) ?? RoadmapMeta(), scope.moment)
    }
  }

  public func decide(_ loaded: (meta: RoadmapMeta, moment: Moment), ids: ActIDSource) throws(Violation) -> ActDecision<Void, RoadmapRefusal> {
    var meta = loaded.meta
    var named: [String] = []
    if let title {
      meta.title = title
      named.append("title")
    }
    if let guide {
      meta.guide = guide
      named.append("guide")
    }
    let valid = try Valid(meta, fields: named, at: loaded.moment)
    let changed = valid.changed(from: loaded.meta)
    guard !changed.isEmpty else { return .unchanged(()) }
    var plan = Plan()
    plan.update(valid, fields: changed)
    plan.undoBy(.restoring(RoadmapMeta.singleton, fields: changed, by: Roadmap.Commands.restoreTree))
    return .write(plan, in: tree.tree, ())
  }
}

// A roadmap's entry as the device holds it, and the subtrees under it that stand: each step that owns a roadmap on the way
// down from it is present (D-3).
struct Branch {
  let entry: RoadmapEntry?
  let standing: [ID<RoadmapEntry>]

  init(of root: ID<RoadmapEntry>, in read: ActReader) throws {
    let roadmaps = try read.inScope(RoadmapEntry.scope) { (account: Reader) throws -> [RoadmapEntry] in
      try account.repository(RoadmapEntry.self).all(in: .drawn)
    }
    let entries = Dictionary(uniqueKeysWithValues: roadmaps.map { ($0.id, $0) })
    let members = roadmaps.filter { (roadmap: RoadmapEntry) -> Bool in
      var seen: Set<ID<RoadmapEntry>> = []
      var parent = roadmap.parent
      while let place = parent, !seen.contains(place.tree) {
        if place.tree == root { return true }
        seen.insert(place.tree)
        parent = entries[place.tree]?.parent
      }
      return false
    }
    var owned: Set<ID<RoadmapEntry>> = []
    for holder in Set(members.compactMap(\.parent?.tree)) {
      try read.inScope(holder.tree) { (scope: Reader) throws -> Void in
        let steps = scope.repository(RoadmapStep.self)
        for member in members {
          guard let place = member.parent, place.tree == holder, try steps.find(place.step, in: .drawn) != nil else { continue }
          owned.insert(member.id)
        }
      }
    }
    func stands(_ id: ID<RoadmapEntry>) -> Bool {
      guard let place = entries[id]?.parent, owned.contains(id) else { return false }
      return place.tree == root || stands(place.tree)
    }
    entry = entries[root]
    standing = members.map(\.id).filter(stands).sorted()
  }
}

// The engine's capture of a tree scope, which a root's visibility is written under so that the reach the server writes is
// predicted with it.
struct CaptureTree: ServerCommand {
  static let name = Roadmap.Commands.captureTree
  static let specs: [any ValueSpec] = []
  let args: [String: JSON] = [:]
}

// §4 a root's visibility: the owner's field, written under the gesture's stamp, so the newest choice stands. The server
// writes the reach of the root and of every standing subtree of its branch, predicted here.
public struct SetVisibility: ActAction {
  public typealias Loaded = (roadmap: RoadmapEntry?, subtrees: [ID<RoadmapEntry>], meta: RoadmapMeta, moment: Moment)

  public let tree: ID<RoadmapEntry>
  public let visibility: String

  public init(tree: ID<RoadmapEntry>, visibility: String) {
    self.tree = tree
    self.visibility = visibility
  }

  public func load(_ read: ActReader) throws -> Loaded {
    let branch = try Branch(of: tree, in: read)
    let meta = try read.inScope(tree.tree) { (scope: Reader) throws -> RoadmapMeta in
      try scope.repository(RoadmapMeta.self).find(RoadmapMeta.singleton, in: .drawn) ?? RoadmapMeta()
    }
    return (branch.entry, branch.standing, meta, read.moment)
  }

  public func decide(_ loaded: Loaded, ids: ActIDSource) throws(Violation) -> ActDecision<Void, RoadmapRefusal> {
    guard let roadmap = loaded.roadmap else { return .refuse(.gone(tree.ref, .predicted)) }
    guard roadmap.parent == nil else {
      return .refuse(.notARoot(Refused(Roadmap.Codes.notARoot, subject: tree.ref, path: .predicted)))
    }
    var meta = loaded.meta
    meta.visibility = visibility
    let valid = try Valid(meta, fields: ["visibility"], at: loaded.moment)
    let chosen = valid.value.visibility
    guard !chosen.utf8.elementsEqual(loaded.meta.visibility.utf8) else { return .unchanged(()) }
    var reaches = [Prediction.write(RoadmapMeta.self, RoadmapMeta.singleton, ["reach": .string(chosen)])]
    for subtree in loaded.subtrees {
      reaches.append(.write(RoadmapMeta.self, RoadmapMeta.singleton, ["reach": .string(chosen)], in: subtree.tree))
    }
    var plan = try Plan(running: CaptureTree(), predicting: reaches)
    plan.update(valid, fields: ["visibility"])
    plan.undoBy(.restoring(RoadmapMeta.singleton, fields: ["visibility"], by: Roadmap.Commands.restoreTree))
    return .write(plan, in: tree.tree, ())
  }
}

// §4 `roadmap.createSubtree {tree, root, step, subtree}`, run in the person's list.
struct CreateSubtreeCommand: ServerCommand {
  static let name = Roadmap.Commands.createSubtree
  static let specs: [any ValueSpec] = []
  let args: [String: JSON]
}

// §4 `roadmap.createSubtree`, predicted so a subtree is made with no connection: the subtree's entry, its meta and genesis
// kinds, and the step's `branch`; the device notes that it made the subtree, as it notes a roadmap. A step this device
// holds as deleted, or knows only by its spent id, is revived first, and noted (§6); of the latter the device knows no
// subtree, so the server answers any it owns.
public struct CreateSubtree: ActAction {
  public struct Result: Sendable {
    public let subtree: ID<RoadmapEntry>
    // What a Redo of the creation plants again: the root of the branch, and whether the step was revived first. Nil for a
    // subtree the step already owned.
    public let creation: (root: ID<RoadmapEntry>, revived: Bool)?
  }

  public typealias Loaded = (roadmap: RoadmapEntry?, pointer: StepPointer?, meta: RoadmapMeta, step: HeldStep)

  public let tree: ID<RoadmapEntry>
  public let step: ID<RoadmapStep>

  public init(tree: ID<RoadmapEntry>, step: ID<RoadmapStep>) {
    self.tree = tree
    self.step = step
  }

  public func load(_ read: ActReader) throws -> Loaded {
    let roadmap = try read.inScope(RoadmapEntry.scope) { (account: Reader) throws -> RoadmapEntry? in
      try account.repository(RoadmapEntry.self).find(tree, in: .drawn)
    }
    let held = try read.inScope(tree.tree) { (scope: Reader) throws -> (meta: RoadmapMeta, step: HeldStep) in
      (try scope.repository(RoadmapMeta.self).find(RoadmapMeta.singleton, in: .drawn) ?? RoadmapMeta(), try HeldStep(step, of: tree, in: scope))
    }
    let pointer = try read.inScope(tree.overlay) { (overlay: Reader) throws -> StepPointer? in
      try overlay.repository(StepPointer.self).find(ID(step.record), in: .drawn)
    }
    return (roadmap, pointer, held.meta, held.step)
  }

  public func decide(_ loaded: Loaded, ids: ActIDSource) throws(Violation) -> ActDecision<Result, RoadmapRefusal> {
    guard loaded.roadmap != nil else { return .refuse(.gone(tree.ref, .predicted)) }
    let held = loaded.step.held
    guard held.isKnown else { return .refuse(.gone(step.ref, .predicted)) }
    if let owned = held.value.branch { return .unchanged(Result(subtree: owned, creation: nil)) }
    guard loaded.pointer == nil else {
      return .refuse(.stepOpensARoadmap(Refused(Roadmap.Codes.stepOpensATree, subject: step.ref, path: .predicted)))
    }
    let depth = loaded.meta.depth + 1
    guard depth <= RoadmapLimits.maxDepth else {
      return .refuse(.depthLimit(Refused(Roadmap.Codes.depthLimit, subject: tree.ref, path: .predicted)))
    }
    let subtree = ids.mint(RoadmapEntry.self)
    let root = loaded.meta.root ?? tree
    let place = RoadmapEntry.Parent(tree: tree, step: step).json
    var planted = [
      Prediction.create(RoadmapEntry.self, subtree, ["parent": place]),
      Prediction.write(RoadmapMeta.self, RoadmapMeta.singleton,
                       ["root": root.json, "parent": place, "depth": JSON(depth), "reach": .string(loaded.meta.reach)], in: subtree.tree),
    ]
    for kind in RoadmapRules.genesisKinds { planted.append(.create(RoadmapKind.self, kind.id, kind.fields, in: subtree.tree)) }
    planted.append(.update(RoadmapStep.self, step, ["branch": subtree.json], in: tree.tree))
    let command = CreateSubtreeCommand(args: ["tree": tree.json, "root": root.json, "step": step.json, "subtree": subtree.json])
    var connection = try Plan(running: command, predicting: planted)
    connection.undoBy(.command(Roadmap.Commands.undoCreateSubtree, input: ["tree": tree.json, "step": step.json, "subtree": subtree.json],
                               ownedFields: [.field(step, "branch", in: tree.tree)], unchangedCreatedRecords: [.of(subtree)],
                               unchangedCreatedScopes: [subtree.tree]))
    connection.device(subtree.made, [:])
    let connected = ScopedPlan(RoadmapEntry.scope, connection)
    let result = Result(subtree: subtree, creation: (root, held.isAbsent))
    guard held.isAbsent else { return .write(ActPlan([connected]), result) }
    let revival = loaded.step.reviving(try Valid(held.value, fields: [], at: loaded.step.moment), fields: [])
    return .write(ActPlan([ScopedPlan(tree.tree, revival), connected]), result)
  }

  // R-8 Redo of the creation: the Undo's inverse act, its sources by ordinal, given recipes of the product's own.
  // `roadmap.redoCreateSubtree` plants a new subtree under `fresh` while the step's `branch` is still the one the Undo
  // cleared, and the device notes that it made `fresh`, so it reads as read while its scopes boot; a step the creation
  // revived is revived again. The Undo's sources walk the creation backwards: the command's
  // inverse first, then the revival's restore.
  public func redo(_ creation: (root: ID<RoadmapEntry>, revived: Bool), under fresh: ID<RoadmapEntry>) -> [ProductSlot] {
    var planted = Plan()
    planted.undoBy(.command(Roadmap.Commands.redoCreateSubtree,
                            input: ["tree": tree.json, "root": creation.root.json, "step": step.json, "subtree": fresh.json],
                            ownedFields: [.field(step, "branch", in: tree.tree)]))
    planted.device(fresh.made, [:])
    let slots = [ProductSlot(index: 0, scope: RoadmapEntry.scope, plan: planted)]
    guard creation.revived else { return slots }
    var alive = Plan()
    alive.undoBy(.restoring(step, life: true, by: Roadmap.Commands.restoreTree))
    return slots + [ProductSlot(index: 1, scope: tree.tree, plan: alive)]
  }
}
