import DomainKit
import RoadmapDomain
import SyncCore
import SyncEngine

// What the room reads of the roadmap it has open: the roadmap and its Board (`OpenRoadmap`), a group of it, a step's row
// and a step's page, and the tree scopes each read starts from. `RoadmapModel` reads them from the phone's copy as it
// changes, and every screen of the room draws them.
extension RoadmapModel {
  // A step as the room shows it wherever it stands, on its Board row, on its own page and on a row of another step's
  // page: the domain's step and card, the kind that names its colour, and what the room offers on it.
  struct Row: Identifiable {
    let step: RoadmapDomain.Step
    let card: BoardRead.Card
    // The kind that owns the step's hue in the roadmap's legend; none where no kind wears it.
    let kind: Kind?
    // Complete is offered on an Up next step and Reset on a Done one, where the domain writes its mark: not on a step
    // that opens a roadmap, whether that roadmap stands or is gone.
    let completes: Bool
    let resets: Bool
    // Delete is offered on every step but the one the roadmap keeps.
    let deletes: Bool
    // The roadmap the step opens, or the subtree it owns, as the room shows it; none for an ordinary step.
    let opening: Opened?

    var id: String { step.id }
  }

  // One of the Board's groups that holds a step, with its rows in the domain's order, and how many steps it counts.
  struct Group: Identifiable {
    let id: BoardRead.Column.Name
    let rows: [Row]
    let count: Int

    init(id: BoardRead.Column.Name, rows: [Row], count: Int? = nil) {
      self.id = id
      self.rows = rows
      self.count = count ?? rows.count
    }
  }

  // A step on its own page: its row, the rows of the steps it requires and of the steps it opens, each in the
  // roadmap's order, the person's workspace of it, and what its … menu offers.
  struct OpenStep {
    let row: Row
    let requires: [Row]
    let opens: [Row]
    let workspace: StepWorkspace
    let offers: Offers

    // What the … menu offers on the step, equal from one reading to the next while the menu would say the same.
    struct Offers: Equatable {
      let step: String
      // How many steps Reset returns to Locked, the domain's `EffectsRead.relocks`; nil where the room offers no Reset.
      let resetRelocks: Int?
      let isPublic: Bool
      let deletes: Bool
    }
  }

  // The tree scope of each roadmap the room reads, as the domain read it, beside its views' records it was read from. A
  // read whose records are the same, as after a change of marks alone, reads the roadmap again over that scope, so it
  // decodes, sorts and indexes none of its steps, links or kinds; any other read decodes again only the records that
  // changed.
  struct TreeScopes {
    private var held: [ID<RoadmapEntry>: (records: [RecordsView.Snapshot], scope: RoadmapTree.TreeScope)] = [:]

    // The tree scope of `id` that its views hold as `records`.
    mutating func scope(of id: ID<RoadmapEntry>, in records: [RecordsView.Snapshot]) throws -> RoadmapTree.TreeScope {
      if let kept = held[id], kept.records == records { return kept.scope }
      let scope = try RoadmapTree.TreeScope(records.flatMap(\.records), over: held[id]?.scope)
      held[id] = (records, scope)
      return scope
    }

    // The roadmaps the room no longer reads go.
    mutating func keep(_ read: Set<ID<RoadmapEntry>>) {
      held = held.filter { read.contains($0.key) }
    }
  }

  // The roadmap the room has open: its row in the person's list, its records as the domain reads them, and its Board.
  struct OpenRoadmap {
    // Where a step's name in an answer leads: the step's page.
    static let stepScheme = "windmill-step"

    let id: ID<RoadmapEntry>
    let listed: ListedRoadmap
    let tree: RoadmapTree
    let graph: FollowGraph
    let board: BoardRead
    // Every step by its id: the one row its Board group, its own page and a row of another step's page all show.
    let rows: [[UInt8]: Row]
    // Up next first; a group with no step is left out.
    let groups: [Group]
    // The person's workspace of each step that has one.
    let workspaces: [ID<RoadmapStep>: StepWorkspace]
    // Its kinds as the room shows them, wherever a kind is listed, chosen or filtered by.
    let legend: RoadmapLegend
    // Its guide and the guides of the roadmaps above it, as the domain reads them.
    let guides: [Guide]
    // Its steps by their names, for an answer that says them.
    let links: AnswerLinks
    // The person owns it: a reader's cover offers no act on it and holds no mark of theirs.
    let owned: Bool
    // Other people can see it: the person's root it stands under, or is, has its link on.
    let isPublic: Bool

    // Nil for a roadmap that does not stand or is not read yet. A roadmap the person does not own, on a reader's cover,
    // offers no Complete, Reset or Delete on any step.
    init?(_ listed: ListedRoadmap, in account: RoadmapAccount, workspaces: [ID<RoadmapStep>: StepWorkspace] = [:], owned: Bool = true) {
      guard let graph = account.graph(listed.id) else { return nil }
      let (tree, board, legend) = (graph.tree, BoardRead(graph), RoadmapLegend(graph.tree))
      let openings = Dictionary(account.openings(of: listed.id).map { (Array($0.opening.node.utf8), $0) }) { first, _ in first }
      let owners = Dictionary(legend.entries.compactMap { (entry: RoadmapLegend.Entry) -> ([UInt8], Kind)? in
        entry.kind.map { (Array(entry.hue.utf8), $0) }
      }) { first, _ in first }
      let kept = EffectsRead(graph, ids: [String]()).kept
      // The names two or more of the person's roadmaps carry, which a row says with the roadmap a subtree stands in.
      let named = openings.isEmpty ? [:] : Dictionary(account.openable(from: listed.id).map { ($0.title ?? "", 1) }, uniquingKeysWith: +)
      let shared = Set(named.filter { $0.value > 1 }.keys)
      let rows = Dictionary(board.cards.compactMap { (card: BoardRead.Card) -> ([UInt8], Row)? in
        guard let held = tree.step(card.id) else { return nil }
        let read = openings[Array(card.id.utf8)]
        let opening = read.map { Opened($0, in: account, of: held, shared: shared) }
        let marks = EffectsRead(graph, ids: [card.id]).marks == true
        return (Array(card.id.utf8), Row(
          step: held, card: card, kind: owners[Array(held.color.utf8)],
          completes: owned && card.column == .upNext && marks, resets: owned && card.column == .done && marks,
          deletes: owned && (kept.map { !$0.utf8.elementsEqual(card.id.utf8) } ?? true), opening: opening))
      }) { first, _ in first }
      id = ID(RecordID(listed.id))
      self.listed = listed
      self.tree = tree
      self.graph = graph
      self.board = board
      self.rows = rows
      self.workspaces = workspaces
      self.legend = legend
      guides = account.guides(listed.id)
      links = AnswerLinks(tree.nodes.filter(\.present).map { AnswerLinks.Target(name: $0.label, address: "\(Self.stepScheme)://\($0.id)") })
      self.owned = owned
      let root = account.location(of: listed.id).place.flatMap { place in account.trees.first { $0.id.utf8.elementsEqual(place.root.utf8) } }
      isPublic = owned && root?.meta?.visibility == "public"
      groups = [BoardRead.Column.Name.upNext, .locked, .done].compactMap { (name: BoardRead.Column.Name) -> Group? in
        let held = (board.columns.first { $0.name == name }?.ids ?? []).compactMap { (step: String) -> Row? in rows[Array(step.utf8)] }
        return held.isEmpty ? nil : Group(id: name, rows: held)
      }
    }

    var everyStepDone: Bool { board.overall.total > 0 && board.overall.done == board.overall.total }

    // Each step that opens a roadmap, with the line the Graph draws under its caption, empty where it draws none (04.6).
    var graphLines: [String: String] {
      Dictionary(rows.values.compactMap { (row: Row) -> (String, String)? in row.opening.map { (row.id, $0.line ?? "") } }) { first, _ in first }
    }

    // The Up next steps in the Board's order, Roadmap Order: what the Graph's *Next* leads with and lists.
    var upNext: [Row] { groups.first { $0.id == .upNext }?.rows ?? [] }

    func step(_ id: String) -> Row? { rows[Array(id.utf8)] }

    // What a delete of these steps, a Reset of one or a draft's links of one would do, as the domain reads it.
    func effects(of steps: some Sequence<String>, links: EffectsRead.Links? = nil) -> EffectsRead { EffectsRead(graph, ids: Array(steps), links: links) }

    // The owner's Done mark on a step its opening sets aside, until it is detached: the steps it alone would open, which
    // stand Locked meanwhile, as the domain reads it; none on a reader's cover or where the step holds no such mark.
    func setAside(of row: Row) -> [String]? { owned ? effects(of: [row.id]).setAside : nil }

    // A step's page; none for a step the roadmap does not hold.
    func page(of step: String) -> OpenStep? {
      guard let row = self.step(step) else { return nil }
      let read = effects(of: [step])
      return OpenStep(row: row, requires: graph.followed(step).compactMap { (followed: Followed) -> Row? in self.step(followed.id) },
                      opens: read.follow.compactMap { (follower: String) -> Row? in self.step(follower) },
                      workspace: workspaces[ID(RecordID(step))] ?? StepWorkspace(),
                      offers: OpenStep.Offers(step: row.id, resetRelocks: row.resets ? read.relocks.count : nil, isPublic: isPublic, deletes: row.deletes))
    }
  }
}
