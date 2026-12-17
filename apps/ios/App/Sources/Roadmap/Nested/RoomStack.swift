import Foundation

// The room's one stack (Roadmap on iOS §6; Roadmap · iOS 07.1b, 07.2, 07.3, 07.11b, 14.7): the root's room and a room of
// its own for each roadmap gone into, each over the one it was gone into from through one of its steps. Every screen
// pushed stands on the one stack, the band is the stack's one band, and Back is the way the person came, never a
// subtree's home: it lets each room it passes go, the deepest first.
extension RoadmapModel {
  // A screen as the room's one stack holds it: a visit made in the root's room or in a roadmap gone into, by how deep.
  struct Stacked: Hashable {
    let depth: Int
    let visit: Visit
  }

  // How many roadmaps deep the room stands: the root's room and a cover's are 0, a roadmap gone into one deeper than the
  // room it was gone into from.
  var depth: Int { outside.map { $0.depth + 1 } ?? 0 }

  // The rooms the person stands in from this one, each roadmap gone into after the one it was gone into from.
  var rooms: [RoadmapModel] { Array(sequence(first: self) { $0.inside }) }

  // The person's own room, which the rooms gone into stand over: where their list is read, links are followed and the band
  // is kept.
  var root: RoadmapModel { outside?.root ?? self }

  // The room on top of the stack, whose screens alone the person can reach: the deepest roadmap gone into, else the root's.
  var deepest: RoadmapModel { inside?.deepest ?? self }

  // The room's one stack: every room's visits, each room's after the visit that went into it. Set by the system, each
  // room takes its own back, so a room whose visit is gone leaves with it.
  var stack: [Stacked] {
    get { rooms.flatMap { room in room.path.map { Stacked(depth: room.depth, visit: $0) } } }
    set {
      var room: RoadmapModel? = self
      while let each = room {
        let visits = newValue.filter { $0.depth == each.depth }.map(\.visit)
        if visits != each.path { each.path = visits }
        room = each.inside
      }
    }
  }

  func stacked(_ visit: Visit) -> Stacked { Stacked(depth: depth, visit: visit) }

  func room(at depth: Int) -> RoadmapModel? { rooms.dropFirst(depth).first }

  // Whether a step's roadmap is gone into from this room: one that can be found and that no room on the stack shows
  // already, so a loop is gone round once and the stack is never deeper than the roadmaps it holds.
  func goesIn(to opening: Opened) -> Bool {
    opening.leads && !root.rooms.contains { $0.shown?.listed.id.utf8.elementsEqual(opening.tree.utf8) == true }
  }

  // Into the roadmap a step opens (07.1b, 07.2, 07.11): its room is pushed on the stack over the screen gone in from.
  func goIn(_ row: Row, by door: Visit.Door) {
    guard owns, let opening = row.opening, goesIn(to: opening) else { return }
    path.append(.roadmap(opening.tree, through: row.id, by: door))
  }

  // A roadmap gone into through one of this room's steps: a room of its own over the copy this room reads, told as the web
  // tells going in, as a subtree where that step owns it and as a roadmap where its pointer opens it, a subtree included.
  func wentIn(_ tree: String, through step: String, by door: Visit.Door) {
    let subtree = shown?.step(step)?.opening?.owned == true
    let room = RoadmapModel(records: records, runner: runner, phone: phone, telemetry: telemetry, wait: wait, role: .inside(tree, subtree: subtree))
    room.outside = self
    inside = room
    let view = shown.map { self.view(of: $0).rawValue } ?? Lens.board.rawValue
    if subtree { telemetry.event("roadmap_subtree_open", properties: ["door": door.rawValue, "view": view, "role": "owner"]) }
    else { telemetry.event("roadmap_tree_open", properties: ["door": door.rawValue, "view": view]) }
    room.observe()
  }

  // The roadmap a room stands in: the one it was gone into, or the one it shows.
  var standing: String? {
    if case .inside(let tree, _) = role { return tree }
    return shown?.id.description
  }

  // §10, a Coach proposal's review: the room comes to show the proposal's roadmap on top, as its own navigation reaches it,
  // its deepest room compared. A root of the person's list is opened, and a subtree gone into from its root down, each through
  // the step that owns it, never a step whose pointer opens it, the rooms already on that way kept and those past them let
  // go. A roadmap the room cannot reach leaves the room as it stands.
  func bringUp(_ treeId: String) {
    let root = self.root
    guard root.deepest.standing.map({ !$0.utf8.elementsEqual(treeId.utf8) }) ?? true else { return }
    let tree = { (id: String) in root.account.trees.first { $0.id.utf8.elementsEqual(id.utf8) } }
    var way: [String] = []
    var next = tree(treeId)
    while let each = next, !way.contains(each.id) {
      way.insert(each.id, at: 0)
      next = each.parent.flatMap { tree($0.tree) }
    }
    guard let first = way.first, root.roadmaps.contains(where: { $0.id.utf8.elementsEqual(first.utf8) }) else { return }
    root.overtakeArrival()
    if root.shown.map({ !$0.id.description.utf8.elementsEqual(first.utf8) }) ?? true { root.open(first, from: .card) }
    root.bringing = Array(way.dropFirst())
    root.goOnBringing()
  }

  // The way `bringUp` set, gone on with: the rooms past the way let go, and the next roadmap on it gone into from the deepest
  // room on the way through the step that owns it, once that room has read its roadmap.
  func goOnBringing() {
    guard let way = bringing else { return }
    let rooms = self.rooms
    var depth = 0
    while depth < way.count, depth + 1 < rooms.count, rooms[depth + 1].standing.map({ $0.utf8.elementsEqual(way[depth].utf8) }) == true { depth += 1 }
    let room = rooms[depth]
    if room.inside != nil, depth == way.count || room.inside?.standing.map({ !$0.utf8.elementsEqual(way[depth].utf8) }) ?? true { room.path = [] }
    guard depth < way.count else { return bringing = nil }
    guard let shown = room.shown else { return }
    let owner = room.account.trees.first { $0.id.utf8.elementsEqual(way[depth].utf8) }?.parent?.step
    guard let row = owner.flatMap({ shown.step($0) }), row.opening?.owned == true else { return bringing = nil }
    room.goIn(row, by: .card)
    guard room.inside != nil else { return bringing = nil }
    goOnBringing()
  }

  // Back from a roadmap gone into, however many rooms it passes: each room leaves with its screens, the deepest first, a
  // note open on one saved and its Back told once. The band is the root's, so it stands on with its Undo for its time; the
  // lines of the roadmap left go with it, and one of the roadmap now on top is offered.
  func cameBack(from room: RoadmapModel) {
    room.path = []
    inside = nil
    root.landed.keep(Set(root.rooms.compactMap { $0.shown?.id }))
    root.offerLanding()
    guard case .inside(_, let subtree) = room.role else { return }
    if subtree { telemetry.event("roadmap_subtree_back", properties: ["role": "owner"]) }
    else { telemetry.event("roadmap_tree_back") }
  }
}
