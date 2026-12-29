import DomainKit
import SyncCore

// Roadmap Coach §4, §5.1: the read abilities, each answering one page of what it read (§5.2) or refusing the call. The
// roadmap a call names is checked first, then the rules of its input, then its cursor.

// `get_tree`: the roadmap's header, its guides, then its steps in get_tree's order, each with the fields asked for. The
// header and the guides open the answer: a roadmap that does not fit one page gives them first, and its steps after.
struct GetTree: RoadmapAbility {
  static let name = "get_tree"

  let treeId: String
  let fields: [StepField]
  let cursor: String?

  init(_ input: JSON) throws {
    treeId = try input.text("treeId")
    fields = StepField.asked(try input.texts(ifAny: "fields"))
    cursor = try input.text(ifAny: "cursor")
  }

  func answer(over standing: StandingRoadmaps, about: String?, reads: TurnReads, ids: () -> String) throws(CoachRefusal) -> AbilityResponse {
    let roadmap = try standing.open(treeId, about: about)
    let guides = standing.guides(of: roadmap)
    let order = roadmap.order()
    let opening = [ReadPages.Entry(under: "tree") { roadmap.header }] + guides.map { guide in ReadPages.Entry(under: "guides") { guide.json } }
    let steps = order.map { id in ReadPages.Entry(under: "steps") { roadmap.step(id, fields: fields) } }
    let pages = ReadPages(lists: ["guides", "steps"], entries: opening + steps, read: .array((guides.map(\.source.id) + order).map(JSON.string)),
                          opening: opening.count)
    return try pages.answer(at: cursor, naming: treeId)
  }
}

// §5.1 A guide Coach reads before it works a roadmap: the folder or the roadmap it is written on, and whether its words are
// the person's own: a folder's are, and a roadmap's where they are written, not inherited, on one that is theirs.
struct GuideRead {
  let source: Guide.Source
  let title: String
  let text: String
  let yours: Bool

  var json: JSON.Object {
    let named = switch source {
    case .folder: "folderId"
    case .roadmap: "treeId"
    }
    return [named: .string(source.id), "title": .string(title), "text": .string(text), "yours": .bool(yours)]
  }
}

extension StandingRoadmaps {
  // §5.1 The guides of a roadmap, as the server's get_tree gives them to an outside assistant: on one of the person's own,
  // their folder's first, then those of their roadmaps above it and its own, farthest first, the domain's `guides` read; on
  // one they only read, its own alone.
  func guides(of roadmap: StandingRoadmap) -> [GuideRead] {
    guard roadmap.tree.own else {
      guard let text = roadmap.tree.meta?.guide, !text.isEmpty else { return [] }
      return [GuideRead(source: .roadmap(roadmap.tree.id, distance: 0), title: roadmap.title ?? "", text: text, yours: false)]
    }
    return account.guides(roadmap.tree.id).map { guide in
      let yours = switch guide.source {
      case .folder: true
      case .roadmap(let tree, _): guide.own && account.byId[tree]?.own == true
      }
      return GuideRead(source: guide.source, title: guide.title, text: guide.text, yours: yours)
    }
  }
}

// `get_nodes`: the steps by exact id, in the order asked. An id asked twice is malformed, and one the roadmap does not show
// refuses the call, the first such in the order asked: a step under a delete the person can still undo among them.
struct GetNodes: RoadmapAbility {
  static let name = "get_nodes"

  let treeId: String
  let nodeIds: [String]
  let fields: [StepField]
  let cursor: String?

  init(_ input: JSON) throws {
    treeId = try input.text("treeId")
    nodeIds = try input.texts(ifAny: "nodeIds") ?? []
    fields = StepField.asked(try input.texts(ifAny: "fields"))
    cursor = try input.text(ifAny: "cursor")
  }

  func answer(over standing: StandingRoadmaps, about: String?, reads: TurnReads, ids: () -> String) throws(CoachRefusal) -> AbilityResponse {
    let roadmap = try standing.open(treeId, about: about)
    var asked = Set<[UInt8]>()
    if let twice = nodeIds.first(where: { !asked.insert(Array($0.utf8)).inserted }) { throw CoachRefusal(.invalidInput, twice) }
    if let unknown = nodeIds.first(where: { roadmap.shown($0) == nil }) { throw CoachRefusal(.unknownStep, unknown) }
    let steps = nodeIds.map { roadmap.step($0, fields: fields) }
    let pages = ReadPages(lists: ["steps"], entries: steps.map { step in ReadPages.Entry(under: "steps") { step } },
                          read: .array(steps.map(JSON.object)))
    return try pages.answer(at: cursor, naming: treeId)
  }
}

// `find_nodes`: the steps that match every filter sent, in the order of the domain's search, a text in either case of every
// letter: a kind the roadmap does not have matches none, nor does a prerequisite no step waits on, and a step whose state is
// unknown matches no state.
struct FindNodes: RoadmapAbility {
  static let name = "find_nodes"

  let treeId: String
  let kind: String?
  let state: String?
  let query: String?
  let prerequisiteId: String?
  let fields: [StepField]
  let cursor: String?

  init(_ input: JSON) throws {
    treeId = try input.text("treeId")
    kind = try input.text(ifAny: "kind")
    state = try input.text(ifAny: "state")
    query = try input.text(ifAny: "query")
    prerequisiteId = try input.text(ifAny: "prerequisiteId")
    fields = StepField.asked(try input.texts(ifAny: "fields"))
    cursor = try input.text(ifAny: "cursor")
  }

  func answer(over standing: StandingRoadmaps, about: String?, reads: TurnReads, ids: () -> String) throws(CoachRefusal) -> AbilityResponse {
    let roadmap = try standing.open(treeId, about: about)
    let found = roadmap.tree.selectNodes(NodeFilter(query: query ?? "", kind: kind), reading: .folded).filter { (id: String) -> Bool in
      state.map { roadmap.state(id)?.rawValue.utf8.elementsEqual($0.utf8) == true } ?? true
    }.filter { (id: String) -> Bool in
      prerequisiteId.map { prerequisite in roadmap.graph.followed(id).contains { $0.id.utf8.elementsEqual(prerequisite.utf8) } } ?? true
    }
    let pages = ReadPages(lists: ["steps"], entries: found.map { id in ReadPages.Entry(under: "steps") { roadmap.step(id, fields: fields) } },
                          read: .array(found.map(JSON.string)))
    return try pages.answer(at: cursor, naming: treeId)
  }
}

// `get_progress`: each step the person has completed as the room shows it, with the date the domain's `progress` read gives
// it, none where it gives none; the newest first, then those of no date, in id byte order at one date.
struct GetProgress: RoadmapAbility {
  static let name = "get_progress"

  let treeId: String
  let cursor: String?

  init(_ input: JSON) throws {
    treeId = try input.text("treeId")
    cursor = try input.text(ifAny: "cursor")
  }

  func answer(over standing: StandingRoadmaps, about: String?, reads: TurnReads, ids: () -> String) throws(CoachRefusal) -> AbilityResponse {
    _ = try standing.open(treeId, about: about)
    let dates = ByText((standing.progress[treeId]?.dates ?? []).map { (Array($0.node.utf8), $0) }) { _, last in last }
    let completed = dates.values.sorted { (one, other) -> Bool in
      let (at, otherAt) = (one.at?.ms ?? 0, other.at?.ms ?? 0)
      return at != otherAt ? at > otherAt : one.node.utf8.lexicographicallyPrecedes(other.node.utf8)
    }
    let pages = ReadPages(lists: ["completed"],
                          entries: completed.map { date in ReadPages.Entry(under: "completed") { ["id": .string(date.node), "at": .of(date.at)] } },
                          read: .array(completed.map { .string($0.node) }))
    return try pages.answer(at: cursor, naming: treeId)
  }
}

// `get_diagnostics`: what is wrong with the roadmap's graph, from the domain's `diagnostics` read, and on a roadmap of the
// person's own what the roadmaps its steps open come to, from its `pointers` read. Each list holds its first 50, and the
// first page counts the rest of each.
struct GetDiagnostics: RoadmapAbility {
  static let name = "get_diagnostics"

  let treeId: String
  let cursor: String?

  init(_ input: JSON) throws {
    treeId = try input.text("treeId")
    cursor = try input.text(ifAny: "cursor")
  }

  func answer(over standing: StandingRoadmaps, about: String?, reads: TurnReads, ids: () -> String) throws(CoachRefusal) -> AbilityResponse {
    let roadmap = try standing.open(treeId, about: about)
    let found = Diagnostics(roadmap.graph)
    let named = { (nodes: Counted) -> JSON in .array(nodes.named.map(JSON.string)) }
    let link = { (edge: RoadmapTree.Edge) -> JSON.Object in ["from": .string(edge.from), "to": .string(edge.to)] }
    let smells: [JSON.Object] = (found.legendEmpty ? [["kind": "empty-legend"]] : [])
      + found.unclaimedHues.map { ["kind": "unclaimed-hue", "hue": .string($0.hue), "count": JSON($0.nodes.count), "nodes": named($0.nodes)] }
      + found.smells.map { ["kind": .string($0.kind.rawValue), "count": JSON($0.nodes.count), "nodes": named($0.nodes)] }
    var lists: [(name: String, entries: [JSON.Object], omitted: Int)] = [
      ("cycles", found.cycles.entries.map { ["count": JSON($0.count), "nodes": named($0)] }, found.cycles.omitted),
      ("dangling", found.missingEdges.entries.map(link), found.missingEdges.omitted),
      ("selfEdges", found.selfEdges.entries.map(link), found.selfEdges.omitted),
      ("smells", smells, 0),
    ]
    if roadmap.tree.own {
      let pointers = PointerDiagnostics(standing.account, tree: treeId)
      let loops = pointers.treeLoops.entries.map { (loop: PointerDiagnostics.TreeLoop) -> JSON.Object in
        var entry: JSON.Object = ["node": .string(loop.node), "path": .array(loop.path.map { ["treeId": .string($0.tree), "title": .of($0.title)] })]
        if loop.pathOmitted > 0 { entry["pathOmitted"] = JSON(loop.pathOmitted) }
        return entry
      }
      lists.append(("treeLoops", loops, pointers.treeLoops.omitted))
      lists.append(("danglingPointers", pointers.danglingPointers.entries.map { ["node": .string($0.node), "treeId": .string($0.tree)] },
                    pointers.danglingPointers.omitted))
    }
    lists.sort { $0.name.utf8.lexicographicallyPrecedes($1.name.utf8) }
    let entries = lists.flatMap { list in list.entries.map { entry in ReadPages.Entry(under: list.name) { entry } } }
    let first = JSON.Object(uniqueKeysWithValues: lists.filter { $0.omitted > 0 }.map { ("\($0.name)Omitted", JSON($0.omitted)) })
    let pages = ReadPages(lists: lists.map { $0.name }, entries: entries, read: .array(lists.flatMap { $0.entries.map(JSON.object) }), first: first)
    return try pages.answer(at: cursor, naming: treeId)
  }
}

// `list_trees`: one row for each roadmap the person owns that stands, in the order of the domain's `list` read, newest
// first: its title, its steps by state, the first titles of its available steps in get_tree's order and its newest completion's
// date. A roadmap the device has not finished bringing has its counts, frontier and date null, and the title the device
// holds of it, null where it holds none. While the device does not hold the person's whole list the call is refused, so
// no roadmap of theirs goes unlisted.
struct ListTrees: RoadmapAbility {
  static let name = "list_trees"

  let cursor: String?

  init(_ input: JSON) throws {
    cursor = try input.text(ifAny: "cursor")
  }

  func answer(over standing: StandingRoadmaps, about: String?, reads: TurnReads, ids: () -> String) throws(CoachRefusal) -> AbilityResponse {
    guard standing.listRead else { throw CoachRefusal(.roadmapUnavailable) }
    let rows = standing.account.list()
    let pages = ReadPages(lists: ["trees"], entries: rows.map { row in ReadPages.Entry(under: "trees") { standing.row(row) } },
                          read: .array(rows.map { .string($0.id) }))
    return try pages.answer(at: cursor, naming: nil)
  }
}

extension StandingRoadmaps {
  // The titles of its frontier a row gives: the rest `counts` counts, and find_nodes answers.
  static let frontierTitles = 10

  // §5.1 list_trees' row of a roadmap the person owns: its title, its steps by state, the first titles of its frontier and its
  // newest completion's date. A roadmap the device has not finished bringing has its counts, frontier and date null, and the title
  // the device holds of it, null where it holds none.
  func row(_ listed: ListedRoadmap) -> JSON.Object {
    guard let roadmap = try? open(listed.id, about: nil) else {
      return ["id": .string(listed.id), "title": .of(listed.title ?? account.byId[listed.id]?.meta?.title), "counts": .null, "frontier": .null,
              "lastCompletedAt": .null]
    }
    let frontier = roadmap.order().filter { roadmap.state($0) == .available }.prefix(Self.frontierTitles).map { JSON.string(roadmap.shown($0)?.label ?? "") }
    return ["id": .string(listed.id), "title": .of(listed.title), "counts": .object(roadmap.counts()), "frontier": .array(frontier),
            "lastCompletedAt": .of(roadmap.lastCompletedAt)]
  }
}
