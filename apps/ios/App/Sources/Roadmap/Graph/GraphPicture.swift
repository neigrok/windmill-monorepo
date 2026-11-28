import CoreText
import UIKit
import RoadmapDomain
import RoadmapLayout
import SyncCore

// A roadmap's picture as RoadmapLayout draws it (Roadmap on iOS §5): every step's seat and tier, every link's bow, and
// each step's caption wrapped under the font the canvas draws it in. It is made off the main actor from the domain's
// read of the roadmap, the captions wrapped while the layout seats the steps. The seats, the tiers, the bows and the
// wrapping are the layout's and a step's state is the domain's: the picture decides none of them.
nonisolated struct GraphPicture: Sendable {
  // What seats a step: all the layout reads of it but whether it is done, each text by its code units, as the layout
  // compares them.
  struct Seated: Sendable, Equatable {
    let id: UTF16Text
    let label: UTF16Text
    let ord: UTF16Text
    let born: Stamp
    let follows: [UTF16Text]
    let hue: UTF16Text
  }

  // The steps the layout reads, in the roadmap's order: what seats each, and whether it is done; and the steps a review
  // proposes, each seated in free room near the steps it links to rather than where the layout grows the roadmap, the first
  // one's caption leading the captions (11.10).
  struct Steps: Sendable, Equatable {
    let seated: [Seated]
    let done: [Bool]
    let proposed: [UTF16Text]

    init(seated: [Seated], done: [Bool], proposed: [UTF16Text] = []) {
      self.seated = seated
      self.done = done
      self.proposed = proposed
    }

    // A roadmap's present steps as the domain reads them: each following what it follows through any step that is
    // gone, and done where its state is complete.
    init(of roadmap: FollowGraph) {
      var seated: [Seated] = []
      var done: [Bool] = []
      for (id, state) in roadmap.states {
        guard let step = roadmap.tree.step(id) else { continue }
        seated.append(Seated(id: UTF16Text(id), label: UTF16Text(step.label), ord: UTF16Text(step.ord), born: step.born,
                             follows: roadmap.followed(id).map { UTF16Text($0.id) }, hue: UTF16Text(step.color)))
        done.append(state == .complete)
      }
      self.init(seated: seated, done: done)
    }
  }

  // A link as the canvas draws it: its two steps by their places, the control point of its curve, the box that holds
  // the curve, and whether it is lit, which a link leaving a done step is.
  struct Bow: Sendable {
    let from: Int
    let to: Int
    let control: Point
    let box: Rect
    let lit: Bool
  }

  // The captions' type: the kit's 13 pt semibold, which the layout's 20 px line holds.
  static let captionSize: CGFloat = 13

  // A step's place in `steps` names it in every list below.
  let steps: Steps
  // The layout that seated the roadmap: radial where the bubble layout threw and the fallback took over.
  let engine: LayoutName
  let seats: [Point]
  let model: RenderModel
  let bows: [Bow]
  // The hues the roadmap's steps wear, and each step's among them.
  let hues: [String]
  let hueOf: [Int]
  let placeOf: [UTF16Text: Int]
  // What the layout's caption placer reads beside the model: the steps near a view, and each step's wrapped caption.
  let grid: SpatialGrid
  let metrics: [UTF16Text: CaptionMetric]

  // The picture of these steps, seated by `engine`, or by the layout's fallback where it refuses them. `previous` is
  // the picture last drawn, which lends its seats and captions where only a step's being done changed, since that
  // moves no seat. `measure` is a text's width in points under the caption's font; the font itself measures where
  // none is given.
  init(_ steps: Steps, after previous: GraphPicture? = nil, by engine: any LayoutEngine = BubbleLayoutEngine(),
       measure: (@Sendable (String) -> Double)? = nil) async throws {
    let tree = try SkillTree(steps: zip(steps.seated, steps.done).map { (step: Seated, done: Bool) -> SkillTree.Step in
      SkillTree.Step(id: step.id.text, label: step.label.text, ord: step.ord.text,
                     born: SkillTree.Stamp(ms: step.born.ms, counter: Int64(step.born.counter), actor: step.born.actor),
                     follows: step.follows.map(\.text), hue: step.hue.text, done: done)
    })
    if let previous, previous.steps.seated == steps.seated {
      self.engine = previous.engine
      seats = previous.seats
      metrics = previous.metrics
    } else {
      // One wrap for each distinct label; a blank label has no caption.
      async let captions = { () -> [UTF16Text: CaptionMetric] in
        let font = UIFont.systemFont(ofSize: Self.captionSize, weight: .semibold)
        let width = measure ?? { (text: String) -> Double in
          CTLineGetTypographicBounds(CTLineCreateWithAttributedString(NSAttributedString(string: text, attributes: [.font: font])), nil, nil, nil)
        }
        var wrapped: [UTF16Text: CaptionMetric?] = [:]
        var metrics: [UTF16Text: CaptionMetric] = [:]
        for step in steps.seated {
          if wrapped[step.label] == nil { wrapped[step.label] = .some(CaptionMetric(wrapping: step.label.text, measure: width)) }
          if let metric = wrapped[step.label] ?? nil { metrics[step.id] = metric }
        }
        return metrics
      }()
      let seating = try Seating(of: tree, by: engine)
      self.engine = seating.engine
      seats = Self.seated(steps.proposed, near: steps, on: seating.seats)
      metrics = await captions
    }
    let model = RenderModel(of: tree, seats: seats)
    self.steps = steps
    self.model = model
    bows = model.links.map { (link: RenderModel.Link) -> Bow in
      let (from, to, control) = (model.nodes[link.from], model.nodes[link.to], model.controlPoint(of: link))
      return Bow(from: link.from, to: link.to, control: control,
                 box: Rect(minX: min(from.x, to.x, control.x), maxX: max(from.x, to.x, control.x),
                           minY: min(from.y, to.y, control.y), maxY: max(from.y, to.y, control.y)),
                 lit: from.tier == .complete)
    }
    var hues: [String] = []
    var known: [UTF16Text: Int] = [:]
    hueOf = steps.seated.map { (step: Seated) -> Int in
      if let place = known[step.hue] { return place }
      known[step.hue] = hues.count
      hues.append(step.hue.text)
      return hues.count - 1
    }
    self.hues = hues
    placeOf = Dictionary(steps.seated.enumerated().map { ($0.element.id, $0.offset) }) { first, _ in first }
    grid = SpatialGrid(model.nodes, cellSize: Theme.nodeSize * 2)
  }

  // How far a proposed step's seat stands from every other step's: room for both discs and a caption between them.
  static let clearance = Theme.nodeSize * 2

  static func distance(_ a: Point, _ b: Point) -> Double { ((a.x - b.x) * (a.x - b.x) + (a.y - b.y) * (a.y - b.y)).squareRoot() }

  // The seats with each proposed step moved to the free seat nearest the steps it links to, those it follows and those that
  // follow it, of which none is proposed itself: of the layout's own seat and the seats on rings around their centre, each
  // ring half a disc wider, those standing `clearance` from every other step, the one whose farthest link is nearest. One
  // linked to none of them, or with no free seat near, keeps the layout's.
  static func seated(_ proposed: [UTF16Text], near steps: Steps, on seats: [Point]) -> [Point] {
    guard !proposed.isEmpty else { return seats }
    let proposing = Set(proposed)
    let place = Dictionary(steps.seated.enumerated().map { ($0.element.id, $0.offset) }) { first, _ in first }
    var moved = seats
    for id in proposed {
      guard let at = place[id] else { continue }
      let linked = steps.seated[at].follows + steps.seated.filter { $0.follows.contains(id) }.map(\.id)
      let points = linked.filter { !proposing.contains($0) }.compactMap { place[$0] }.map { seats[$0] }
      guard !points.isEmpty else { continue }
      let centre = Point(x: points.map(\.x).reduce(0, +) / Double(points.count), y: points.map(\.y).reduce(0, +) / Double(points.count))
      let others = moved.indices.filter { $0 != at }.map { moved[$0] }
      let free = { (seat: Point) -> Bool in others.allSatisfy { (other: Point) -> Bool in distance(other, seat) >= clearance } }
      let reach = { (seat: Point) -> Double in points.map { (point: Point) -> Double in distance(point, seat) }.max() ?? 0 }
      let rings = (1...48).flatMap { (ring: Int) -> [Point] in
        let radius = Double(ring) * Theme.nodeSize / 2
        return (0..<24).map { (turn: Int) -> Point in
          let angle = -Double.pi / 2 + Double(turn) * Double.pi / 12
          return Point(x: centre.x + radius * cos(angle), y: centre.y + radius * sin(angle))
        }
      }
      if let seat = ([seats[at], centre] + rings).filter(free).min(by: { reach($0) < reach($1) }) { moved[at] = seat }
    }
    return moved
  }

  // How many steps are seated inside a world rectangle.
  func steps(in box: Rect) -> Int {
    model.nodes.count { $0.x >= box.minX && $0.x <= box.maxX && $0.y >= box.minY && $0.y <= box.maxY }
  }
}
