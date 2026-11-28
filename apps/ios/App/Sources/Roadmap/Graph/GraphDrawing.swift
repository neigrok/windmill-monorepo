import SwiftUI
import RoadmapDomain
import RoadmapLayout

// What a proposal's review draws over the picture (Roadmap · iOS 11.10): each step the set adds, changes or removes, and each
// link it adds or drops, by the ids the picture seats. The room's own Graph draws none.
nonisolated struct GraphMarks: Equatable, Sendable {
  // A link by its two steps, whichever the picture seats it from.
  struct Link: Hashable, Sendable {
    let ends: Set<UTF16Text>

    init(_ one: UTF16Text, _ other: UTF16Text) { ends = [one, other] }
  }

  var steps: [UTF16Text: ProposalReview.Mark] = [:]
  var links: [Link: ProposalReview.Mark] = [:]

  static let none = GraphMarks()

  // A review's union as the review draws it: each step and each link it follows by its mark, the ones kept left out.
  init(_ review: ProposalReview) {
    for step in review.steps {
      if step.mark != .kept { steps[UTF16Text(step.id)] = step.mark }
      for follows in step.follows where follows.mark != .kept { links[Link(UTF16Text(step.id), UTF16Text(follows.id))] = follows.mark }
    }
  }

  init() {}
}

// One frame of the Graph (Roadmap · iOS 04.1, 04.2, 04.4, 04.6 and the kit's Graph node): the picture's connectors, discs
// and captions as the camera holds them, a step that opens a roadmap marked beside its caption with that roadmap's
// progress under it. Every seat, bow and caption box is the layout's; the forms are the kit's,
// each a share of the body the layout gives a step, so discs, rings and connectors grow with the zoom together. It
// draws only what the camera holds: a connector whose curve's box and a disc whose reach miss the canvas are left out,
// and each form is one path a colour, filled once. Two frames are equal when they draw the same.
nonisolated struct GraphDrawing: Equatable {
  // The kit's node is 42 pt across at the phone's working zoom, the layout's body there: a Done disc fills it, an Up
  // next disc is 38 inside a 54 halo, a Locked disc is its 38 fill inside a ring to 42, the dot is 12, and the
  // selection ring is 2.5 wide around 52.
  static let inner = 38.0 / 42
  static let halo = 54.0 / 42
  static let dot = 12.0 / 42
  static let ringInside = 52.0 / 42
  static let ringStroke = 2.5 / 42
  // The selection ring is drawn at any zoom: never thinner than this, nor closer to its disc.
  static let thinnestRing = 1.5
  static let nearestRing = 3.0
  // A connector is 2 pt wide at the phone's working zoom. One thinner than a fifth of a point is not drawn: at that
  // width the web's ribbon leaves no pixel either.
  static let connector = 2.0
  static let thinnestConnector = 0.2
  static let captionFont = Font.system(size: GraphPicture.captionSize, weight: .semibold)
  // The stack mark before a caption of a step that opens a roadmap: the kit's 14 pt, 6 pt clear of the words.
  static let markSize = 14.0
  static let markGap = 6.0

  let picture: GraphPicture
  // The camera the picture is drawn under: the one a person moves, or the stop a held pinch keeps.
  let camera: GraphCamera
  let captions: [Caption]
  // The selected step, by its place.
  let selected: Int?
  // The steps that open a roadmap, with the line under each caption, empty where none is drawn.
  let opened: [UTF16Text: String]
  // Each disc drawn as one square of its colour, in place of the kit's forms.
  let squared: Bool
  // What a proposal's review draws over the picture.
  let marks: GraphMarks

  // The frame `pinch` has the canvas draw at `camera`: the picture as it is at rest, unless a pinch is under way with
  // more than `crowd` steps in view. Then `held` draws the nearest of the pinch's stops, without captions, since the
  // layout seats them for the camera a person moves; and `coarse` squares the discs. `layered` draws as `live`: its
  // surface composites the canvas at every camera.
  init(picture: GraphPicture, camera: GraphCamera, captions: [Caption], selected: Int?, opened: [UTF16Text: String] = [:],
       marks: GraphMarks = .none, pinched: GraphCamera.Pinched? = nil, by pinch: GraphPinch = .live, crowd: Int = GraphPinch.crowd) {
    self.picture = picture
    self.selected = selected
    self.opened = opened
    self.marks = marks
    let way: GraphPinch = pinched != nil && pinch != .live && picture.steps(in: camera.holds()) > crowd ? pinch : .live
    squared = way == .coarse
    guard way == .held, let pinched else {
      (self.camera, self.captions) = (camera, captions)
      return
    }
    var stop = pinched.from
    stop.zoom(by: pow(GraphPinch.reach, (log(camera.frame.zoom / pinched.from.frame.zoom) / log(GraphPinch.reach)).rounded()), about: pinched.about)
    (self.camera, self.captions) = (stop, [])
  }

  // A picture is what its steps make it, and a caption what it says and where.
  static func == (one: GraphDrawing, other: GraphDrawing) -> Bool {
    one.camera == other.camera && one.selected == other.selected && one.squared == other.squared && one.opened == other.opened
      && one.marks == other.marks && one.picture.steps == other.picture.steps
      && one.captions.elementsEqual(other.captions) { (a: Caption, b: Caption) -> Bool in
        a.id == b.id && a.left == b.left && a.top == b.top && a.width == b.width && a.shown == b.shown && a.lines == b.lines
      }
  }

  func draw(in context: inout GraphicsContext) {
    let nodes = picture.model.nodes
    let stroke = Self.connector * camera.frame.zoom / Theme.phoneWorkingZoom
    if stroke >= Self.thinnestConnector {
      let held = camera.holds(margin: stroke)
      var (lit, unlit, added, dropped) = (Path(), Path(), Path(), Path())
      var minuses: [CGPoint] = []
      for bow in picture.bows where bow.box.maxX >= held.minX && bow.box.minX <= held.maxX && bow.box.maxY >= held.minY && bow.box.minY <= held.maxY {
        let (from, to, control) = (camera.screen(nodes[bow.from].x, nodes[bow.from].y), camera.screen(nodes[bow.to].x, nodes[bow.to].y),
                                   camera.screen(bow.control.x, bow.control.y))
        let mark = marks.links.isEmpty ? nil : marks.links[GraphMarks.Link(picture.steps.seated[bow.from].id, picture.steps.seated[bow.to].id)]
        if mark == .added {
          added.move(to: from)
          added.addQuadCurve(to: to, control: control)
        } else if mark == .removed {
          dropped.move(to: from)
          dropped.addQuadCurve(to: to, control: control)
          minuses.append(CGPoint(x: (from.x + to.x) / 4 + control.x / 2, y: (from.y + to.y) / 4 + control.y / 2))
        } else if bow.lit {
          lit.move(to: from)
          lit.addQuadCurve(to: to, control: control)
        } else {
          unlit.move(to: from)
          unlit.addQuadCurve(to: to, control: control)
        }
      }
      context.stroke(unlit, with: .color(RoadmapPalette.connector), style: StrokeStyle(lineWidth: stroke, lineCap: .round))
      context.stroke(lit, with: .color(RoadmapPalette.connectorLit), style: StrokeStyle(lineWidth: stroke, lineCap: .round))
      // 11.10: a link the set adds dashed in the accent, and one it drops dotted with a minus at its middle.
      let scale = stroke / Self.connector
      context.stroke(added, with: .color(RoadmapPalette.accent), style: StrokeStyle(lineWidth: stroke, lineCap: .round, dash: [6 * scale, 5 * scale]))
      context.stroke(dropped, with: .color(RoadmapPalette.inkDim), style: StrokeStyle(lineWidth: stroke, lineCap: .round, dash: [0.5, 5 * scale]))
      for minus in minuses { Self.badge(in: &context, at: minus, side: 18 * scale, fill: RoadmapPalette.inkDim, symbol: "minus") }
    }

    // The farthest any part of a step is drawn from its seat: a crowned root's selection ring.
    let reach = max(camera.body(crowned: true) * (Self.ringInside / 2 + Self.ringStroke), camera.body(crowned: true) / 2 + Self.nearestRing + Self.thinnestRing)
    let held = camera.holds(margin: reach)
    let blank = [Path](repeating: Path(), count: picture.hues.count)
    var (halos, dots, done, upNext, lockedRings, lockedFills, lockedDots) = (Path(), Path(), blank, blank, blank, blank, blank)
    var badges: [(centre: CGPoint, body: Double, mark: ProposalReview.Mark)] = []
    for (place, node) in nodes.enumerated() where node.x >= held.minX && node.x <= held.maxX && node.y >= held.minY && node.y <= held.maxY {
      let (centre, body, hue) = (camera.screen(node.x, node.y), camera.body(crowned: node.crowned), picture.hueOf[place])
      if let mark = marks.steps.isEmpty ? nil : marks.steps[picture.steps.seated[place].id] {
        badges.append((centre, body, mark))
        // 11.10: a step the set adds is a ring dashed in the accent with a plus, drawn below, not the kit's disc.
        if mark == .added { continue }
      }
      let disc = { (across: Double) -> CGRect in CGRect(x: centre.x - across / 2, y: centre.y - across / 2, width: across, height: across) }
      // A squared step is one square as wide as its body: a Locked one in its kind's locked fill, any other in its kind's colour.
      if squared {
        if node.tier == .locked { lockedFills[hue].addRect(disc(body)) } else { done[hue].addRect(disc(body)) }
        continue
      }
      switch node.tier {
      case .complete:
        done[hue].addEllipse(in: disc(body))
        dots.addEllipse(in: disc(body * Self.dot))
      case .available:
        if place != selected { halos.addEllipse(in: disc(body * Self.halo)) }
        upNext[hue].addEllipse(in: disc(body * Self.inner))
        dots.addEllipse(in: disc(body * Self.dot))
      case .locked:
        lockedRings[hue].addEllipse(in: disc(body))
        lockedFills[hue].addEllipse(in: disc(body * Self.inner))
        lockedDots[hue].addEllipse(in: disc(body * Self.dot))
      }
    }
    context.fill(halos, with: .color(RoadmapPalette.accentSoft))
    for (hue, name) in picture.hues.enumerated() {
      let locked = RoadmapPalette.locked(name)
      context.fill(lockedRings[hue], with: .color(locked.ring))
      context.fill(lockedFills[hue], with: .color(locked.fill))
      context.fill(lockedDots[hue], with: .color(locked.glyph))
      context.fill(upNext[hue], with: .color(RoadmapPalette.kind(name)))
      context.fill(done[hue], with: .color(RoadmapPalette.kind(name)))
    }
    context.fill(dots, with: .color(RoadmapPalette.canvas))
    for (centre, body, mark) in badges {
      let disc = CGRect(x: centre.x - body / 2, y: centre.y - body / 2, width: body, height: body)
      switch mark {
      case .added:
        context.fill(Path(ellipseIn: disc), with: .color(RoadmapPalette.accentSoft))
        context.stroke(Path(ellipseIn: disc), with: .color(RoadmapPalette.accent), style: StrokeStyle(lineWidth: max(1, body * Self.ringStroke), dash: [body / 8, body / 12]))
        Self.badge(in: &context, at: centre, side: body * 0.5, fill: .clear, symbol: "plus", tint: RoadmapPalette.accent)
      case .changed: Self.badge(in: &context, at: CGPoint(x: centre.x + body * 0.36, y: centre.y - body * 0.36), side: body * 0.48, fill: RoadmapPalette.accent, symbol: "pencil")
      case .removed:
        context.fill(Path(ellipseIn: disc.insetBy(dx: -1, dy: -1)), with: .color(RoadmapPalette.removedVeil))
        Self.badge(in: &context, at: CGPoint(x: centre.x + body * 0.36, y: centre.y - body * 0.36), side: body * 0.48, fill: RoadmapPalette.inkDim, symbol: "minus")
      case .kept: break
      }
    }

    if let selected {
      let (node, body) = (nodes[selected], camera.body(crowned: nodes[selected].crowned))
      let (width, inside) = (max(body * Self.ringStroke, Self.thinnestRing), max(body * Self.ringInside, body + Self.nearestRing * 2))
      let (centre, across) = (camera.screen(node.x, node.y), inside + width)
      context.stroke(Path(ellipseIn: CGRect(x: centre.x - across / 2, y: centre.y - across / 2, width: across, height: across)),
                     with: .color(RoadmapPalette.ink), lineWidth: width)
    }

    // A caption is drawn in the box the layout gave it, a line to each 20 pt, once it is past its wait. A step that opens a
    // roadmap wears the stack mark before its caption's first line and that roadmap's line under its last (04.6).
    for caption in captions where caption.shown {
      guard let place = picture.placeOf[caption.id] else { continue }
      let ink = marks.steps[caption.id] == .added ? RoadmapPalette.accent : nodes[place].tier == .locked ? RoadmapPalette.inkDim : RoadmapPalette.ink
      let centre = caption.left + caption.width / 2
      for (line, text) in caption.lines.enumerated() {
        context.draw(Text(verbatim: text).font(Self.captionFont).foregroundStyle(ink),
                     at: CGPoint(x: centre, y: caption.top + (Double(line) + 0.5) * Theme.Caption.linePx))
      }
      guard let below = opened[caption.id], let first = caption.lines.first else { continue }
      let width = Double(context.resolve(Text(verbatim: first).font(Self.captionFont)).measure(in: CGSize(width: Double.infinity, height: Double.infinity)).width)
      var mark = context.resolve(Image(systemName: "square.stack.3d.up"))
      mark.shading = .color(RoadmapPalette.inkDim)
      let side = Self.markSize
      context.draw(mark, in: CGRect(x: centre - width / 2 - Self.markGap - side, y: caption.top + (Theme.Caption.linePx - side) / 2, width: side, height: side))
      if !below.isEmpty {
        context.draw(Text(verbatim: below).font(.footnote).foregroundStyle(RoadmapPalette.inkDim),
                     at: CGPoint(x: centre, y: caption.top + (Double(caption.lines.count) + 0.5) * Theme.Caption.linePx))
      }
    }
  }

  // A small round mark over the picture: a disc of `fill` holding a symbol, a review's plus, pencil or minus.
  static func badge(in context: inout GraphicsContext, at centre: CGPoint, side: Double, fill: Color, symbol: String, tint: Color = RoadmapPalette.canvas) {
    let box = CGRect(x: centre.x - side / 2, y: centre.y - side / 2, width: side, height: side)
    context.fill(Path(ellipseIn: box), with: .color(fill))
    var glyph = context.resolve(Image(systemName: symbol))
    glyph.shading = .color(tint)
    context.draw(glyph, in: box.insetBy(dx: side * 0.24, dy: side * 0.24))
  }
}
