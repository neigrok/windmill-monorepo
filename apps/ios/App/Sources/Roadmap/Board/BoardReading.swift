import Foundation
import Observation
import RoadmapDomain
import SyncEngine
import SyncObservation

// What the Board shows of the open roadmap (Roadmap · iOS F.1, F.21 to F.23): its groups in the order Roadmap Details
// chose, and while Find is up those that match its words and its kinds. Which steps a query keeps and in what order is the
// domain's `BoardRead`. The order lasts the visit, as the web's room keeps its query, and Find's words and kinds last as
// long as Find; nothing of them is stored. The words typed change at every key, so only the Board's list reads them. The
// room tells it each read of the open roadmap and the view it shows: Find is the Board's, so it ends once the Graph is
// shown, and a step an act made is brought into view once the phone's copy holds it and no chat stands over the Board.
@Observable @MainActor
final class BoardReading {
  @ObservationIgnored private let _$observationRegistrar = DidSetRegistrar()
  // The Board as it is drawn: every part of it reads this one value, so held, nothing on the Board moves (`BoardSettling`).
  struct Shown {
    let open: RoadmapModel.OpenRoadmap
    let groups: [RoadmapModel.Group]
    // Find narrows the Board, so each group is listed whole, under how many of its steps match.
    let finding: Bool

    // Nothing is Up next or Locked: the Board says so, and Done stands on the Board itself, so it is never blank.
    var everyStepDone: Bool { open.everyStepDone && !finding }
  }

  // How many of Locked's steps the Board lists at rest, the nearest to Up next (F.23).
  static let nearest = 5

  let telemetry: any Telemetry
  let settling: BoardSettling
  private(set) var sort = BoardQuery.Sort.roadmap {
    didSet { settling.settle() }
  }
  // Find is up, with its field at the foot. Closed, by its own close or by the Board leaving the screen, it tells the
  // words it last looked for where no search told them, and then looks for nothing.
  var finds = false {
    didSet {
      guard finds != oldValue else { return }
      settling.settle()
      guard oldValue else { return }
      searched()
      (finding, kinds, looked, told) = ("", [], "", "")
    }
  }
  // The words Find looks for, as typed.
  var finding = "" {
    didSet {
      guard finding != oldValue else { return }
      settling.settle()
      if !needle.isEmpty { looked = needle }
    }
  }
  // The hues Find keeps, each a token in its field; none keeps every kind.
  var kinds: [String] = [] {
    didSet { if kinds != oldValue { settling.settle() } }
  }
  // The step last brought into view, which the list scrolls to.
  private(set) var brought: String?
  // The words Find last looked for, kept as the field empties, which the system's close may do before it closes Find;
  // and the words last told as searched, so a search is told once.
  @ObservationIgnored private var looked = ""
  @ObservationIgnored private var told = ""
  // The view the room shows of the open roadmap.
  @ObservationIgnored private(set) var lens = RoadmapModel.Lens.board {
    didSet {
      guard lens != .board else { return }
      finds = false
      brought = nil
    }
  }
  // The steps an act made, which the Board washes once the phone's copy holds one of them, bringing the first into view
  // where the act asks for it.
  @ObservationIgnored private var arriving: (steps: [String], intoView: Bool)?

  init(telemetry: any Telemetry, wait: @escaping RoadmapModel.Wait) {
    self.telemetry = telemetry
    settling = BoardSettling(wait: wait)
  }

  // What Find looks for without the blanks around it, as the Board says it; the domain's read trims the words itself.
  var needle: String { finding.trimmingCharacters(in: .whitespacesAndNewlines) }

  var narrows: Bool { !needle.isEmpty || !kinds.isEmpty }

  // Find is up and looks for nothing yet, so the kinds in use stand in the Board's place (F.21). A roadmap whose steps wear
  // one kind has none to narrow by, and its Board stays in sight.
  func listsKinds(of legend: RoadmapLegend) -> Bool { finds && !narrows && !legend.inUse.isEmpty }

  // With nothing asked the groups are the open roadmap's own; otherwise the domain reads the roadmap under the query, and
  // each step kept is the row the open roadmap holds for it.
  func shown(in open: RoadmapModel.OpenRoadmap) -> Shown {
    if let standing = settling.shown(in: open) { return standing }
    guard sort != .roadmap || narrows else { return Shown(open: open, groups: open.groups, finding: false) }

    let read = BoardRead(open.graph, BoardQuery(sort: sort, kinds: kinds, search: finding))
    let groups = [BoardRead.Column.Name.upNext, .locked, .done].compactMap { (name: BoardRead.Column.Name) -> RoadmapModel.Group? in
      let rows = (read.columns.first { $0.name == name }?.ids ?? []).compactMap { (step: String) -> RoadmapModel.Row? in open.step(step) }
      return rows.isEmpty ? nil : RoadmapModel.Group(id: name, rows: rows)
    }
    return Shown(open: open, groups: groups, finding: narrows)
  }

  // Locked as the Board lists it at rest: its first steps in the group's order, and after them the step last brought into
  // view where it is none of these, so a step just made is always on the Board.
  func nearest(of locked: RoadmapModel.Group) -> [RoadmapModel.Row] {
    let nearest = Array(locked.rows.prefix(Self.nearest))
    guard let step = brought, !nearest.contains(where: { $0.id == step }), let row = locked.rows.first(where: { $0.id == step }) else { return nearest }
    return nearest + [row]
  }

  // The Roadmap Order picker's choice: how Up next and Locked are ordered. Done stays newest completed first.
  func pick(_ sort: BoardQuery.Sort) {
    guard sort != self.sort else { return }
    self.sort = sort
    telemetry.event("roadmap_board_sort", properties: ["sort": sort.rawValue])
  }

  // A kind picked from Find's list, which joins the field as a token.
  func find(kind hue: String) {
    guard !kinds.contains(hue) else { return }
    kinds.append(hue)
    telemetry.event("roadmap_board_search", properties: ["what": "kind"])
  }

  // Find's search key, or Find closed on words it looked for: a search is told once, by no word of it.
  func searched() {
    guard !looked.isEmpty, looked != told else { return }
    told = looked
    telemetry.event("roadmap_board_search", properties: ["what": "words"])
  }

  // An act made these steps, the first of them brought into view where the act asks for it.
  func bring(_ steps: [String], intoView: Bool) {
    guard !steps.isEmpty else { return }
    arriving = (steps, intoView)
  }

  // The room read the open roadmap, which it shows in `lens`, or the chat that covered it closed. Steps an act made that the
  // copy now holds arrive on the Board, once it is in sight.
  // Where one is brought into view, each part of Find's query that alone hides it is cleared, as the domain reads them
  // (`BoardRead.revealing`), and Find left with nothing to look for ends.
  func read(_ open: RoadmapModel.OpenRoadmap, shown lens: RoadmapModel.Lens, underChat: Bool) {
    self.lens = lens
    settling.read(open)
    guard !underChat, let arriving, let first = arriving.steps.first(where: { open.step($0) != nil }) else { return }
    self.arriving = nil
    guard lens == .board else { return }

    settling.settle()
    if arriving.intoView {
      let hiding = BoardRead.revealing(open.graph, BoardQuery(kinds: kinds, search: needle, reveal: first)) ?? []
      if hiding.contains(.kinds) { kinds = [] }
      if hiding.contains(.search) { finding = "" }
      if !narrows { finds = false }
      brought = first
    }
    settling.wash(arriving.steps)
  }

  // Another roadmap opened: the Board asks nothing of it yet, and Find ends.
  func forget() {
    settling.settle()
    (sort, finds, brought, arriving) = (.roadmap, false, nil, nil)
  }
}
