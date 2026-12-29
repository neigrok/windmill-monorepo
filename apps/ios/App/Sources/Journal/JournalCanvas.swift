import SwiftUI
import UIKit
import Synchronization
import DomainKit
import JournalDomain
import SyncObservation

// Where an earlier page stands, in points from the top of the pages.
nonisolated struct PagePlace: Equatable, Sendable {
  let day: LocalDay
  let top: CGFloat
  let bottom: CGFloat
}

// Where a way across the canvas leads: today's page, an earlier one, or the line in one where a passage begins.
nonisolated enum CanvasPlace: Equatable, Sendable {
  case today
  case page(LocalDay)
  case passage(NSRange, on: LocalDay)

  var earlierDay: LocalDay? {
    switch self {
    case .today: nil
    case .page(let day), .passage(_, let day): day
    }
  }
}

// The pages one under another, each in its room, which its content alone decides: so a page is as tall away from the screen as on it,
// and none is asked for its size. The stack is as tall as all of them, though only some are views. It leaves word of where it has put
// them.
nonisolated struct PageStack: Layout {
  final class Places: Sendable {
    private struct Told { var pages: [PagePlace] = []; var mark: Mark? }
    struct Mark: Equatable { let place: CanvasPlace; let top: CGFloat; let bottom: CGFloat }

    private let told = Mutex(Told())
    var last: [PagePlace] { told.withLock { $0.pages } }
    var mark: Mark? { told.withLock { $0.mark } }

    func tell(_ pages: [PagePlace], mark: Mark? = nil) { told.withLock { $0 = Told(pages: pages, mark: mark) } }
  }

  // Which page a view is, and whether it draws the page's words or is read aloud alone.
  struct ViewedPage: Sendable { let day: LocalDay; let isDrawn: Bool }
  struct Viewed: LayoutValueKey { static let defaultValue: ViewedPage? = nil }

  // Where a way leads. An empty view stands there, since a glide to a page itself ends elsewhere as other pages come and go in the list
  // (iOS 27.0).
  struct Led: LayoutValueKey { static let defaultValue: CanvasPlace? = nil }

  // The places as they were last reckoned. SwiftUI asks for them some nine times as the room opens, and each reckoning costs something
  // for every page, so they stand until anything they hang on is another: that alone decides, whatever else SwiftUI has changed.
  struct Reckoned {
    struct Basis: Equatable { let rooms: [PageRoom]; let drawn: Set<LocalDay>; let landed: Int; let width: CGFloat }

    let basis: Basis
    let pages: [PagePlace]
    let placeOfDay: [LocalDay: PagePlace]
    // The pages among them that are not measured yet.
    let rest: [PageRoom]
  }

  let rooms: [PageRoom]
  let heights: PageHeights
  // How often heights have come in: another number is another layout.
  let landed: Int
  let canvas: CanvasStand

  func makeCache(subviews: Subviews) -> Reckoned? { nil }
  func updateCache(_ cache: inout Reckoned?, subviews: Subviews) {}

  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout Reckoned?) -> CGSize {
    let costs = YearProbe.begins(); defer { YearProbe.ends("sizeThatFits", costs) }
    let width = proposal.replacingUnspecifiedDimensions().width
    if YearProbe.traces { print("TRACE asked at", width) }
    return CGSize(width: width, height: reckoned(subviews, in: width, &cache)?.pages.last?.bottom ?? 0)
  }

  func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout Reckoned?) {
    let costs = YearProbe.begins(); defer { YearProbe.ends("placeSubviews", costs) }
    let reckoned = reckoned(subviews, in: bounds.width, &cache)
    var mark: Places.Mark?
    for subview in subviews {
      if let page = subview[Viewed.self].flatMap({ reckoned?.placeOfDay[$0.day] }) {
        put(subview, from: page.top, to: page.bottom, in: bounds)
      } else if let place = subview[Led.self], let page = place.earlierDay.flatMap({ reckoned?.placeOfDay[$0] }) {
        let stands = self.mark(at: place, on: page, in: bounds.width)
        put(subview, from: stands.top, to: stands.bottom, in: bounds)
        mark = stands
      } else {
        subview.place(at: bounds.origin, proposal: .zero)
      }
    }
    if YearProbe.traces { print("TRACE places at", bounds.width, "end at", Int(reckoned?.pages.last?.bottom ?? 0), "as before", reckoned?.pages == canvas.places.last) }
    canvas.places.tell(reckoned?.pages ?? [], mark: mark)
    if let reckoned { heights.measure(reckoned.rest, in: bounds.width, for: canvas) }
  }

  private func put(_ subview: Subviews.Element, from top: CGFloat, to bottom: CGFloat, in bounds: CGRect) {
    subview.place(at: CGPoint(x: bounds.minX, y: bounds.minY + top), proposal: ProposedViewSize(width: bounds.width, height: bottom - top))
  }

  private func mark(at place: CanvasPlace, on page: PagePlace, in width: CGFloat) -> Places.Mark {
    guard case .passage(let passage, let day) = place, let room = rooms.first(where: { $0.day == day }) else {
      return Places.Mark(place: place, top: page.top, bottom: page.bottom)
    }
    let line = YearProbe.wrong.contains("wrong=passage") ? page.top : page.top + room.offset(of: passage, in: width - 2 * PageRoom.margin)
    return Places.Mark(place: place, top: line, bottom: line + 1)
  }

  // Before the screen's own width the system asks at 0 and at 48, the margins alone, each time the room opens (iOS 18.6 and 27.2):
  // no page stands there, and none is measured for it.
  private func reckoned(_ subviews: Subviews, in width: CGFloat, _ cache: inout Reckoned?) -> Reckoned? {
    let costs = YearProbe.begins(); defer { YearProbe.ends("reckoned", costs) }
    guard width > 2 * PageRoom.margin || YearProbe.wrong.contains("wrong=zero") else { Asked.tell("refused", width, rooms.count, 0); return nil }

    let drawn = Set(subviews.compactMap { subview in subview[Viewed.self].flatMap { $0.isDrawn ? $0.day : nil } })
    let wrong = YearProbe.wrong
    let basis = Reckoned.Basis(rooms: wrong.contains("wrong=oldrooms") ? [] : rooms, drawn: wrong.contains("wrong=olddrawn") ? [] : drawn,
                               landed: wrong.contains("wrong=oldlanded") ? 0 : landed, width: wrong.contains("wrong=oldwidth") ? 0 : PageHeights.inside(width))
    if let cache, cache.basis == basis { return cache }

    let (heights, rest) = heights.heights(of: rooms, drawn: drawn, in: width)
    var top: CGFloat = 0
    let pages = zip(rooms, heights).map { room, height in
      let page = PagePlace(day: room.day, top: top, bottom: top + height)
      top = page.bottom + JournalScreen.pageSpacing
      return page
    }
    cache = Reckoned(basis: basis, pages: pages, placeOfDay: Dictionary(uniqueKeysWithValues: pages.map { ($0.day, $0) }), rest: rest)
    return cache
  }
}

// How tall the pages of the canvas are. Words cost to measure, so a layout measures those of the pages it draws alone and reckons the
// others from how long they are. One pass away from the main thread measures these, and they come in once, all together. Nobody but the
// heights knows which of the two a height is. The journal holds them, not the canvas, so the room opened again measures nothing. A
// page's date row and its words are measured apart, each again only when it is another: an echo count that comes measures no words.
nonisolated final class PageHeights: Sendable {
  // How often heights have come in, for whoever lays the pages out.
  @MainActor @Observable final class Landed {
    @ObservationIgnored private let _$observationRegistrar = DidSetRegistrar()
    fileprivate(set) var count = 0
  }

  // How tall one thing stands at the last two widths asked for: a phone that opens has two, closed and open, and goes from one to the
  // other and back.
  private struct Measured {
    private var known: [(width: CGFloat, height: CGFloat)] = []

    func height(in width: CGFloat) -> CGFloat? { known.first { $0.width == width }?.height }
    mutating func take(_ height: CGFloat, in width: CGFloat) { known = known.filter { $0.width != width }.suffix(YearProbe.wrong.contains("wrong=oneslot") ? 0 : 1) + [(width, height)] }
  }

  private struct Page {
    let room: PageRoom
    var row = Measured()
    var words = Measured()

    func isMeasured(in width: CGFloat) -> Bool { row.height(in: width) != nil && words.height(in: width) != nil }

    // The page with another content, which keeps what was measured of a part that is as it was.
    func holding(_ room: PageRoom) -> Page {
      Page(room: room, row: room.row == self.room.row ? row : Measured(), words: room.words == self.room.words && !YearProbe.wrong.contains("wrong=together") ? words : Measured())
    }

    mutating func measure(in width: CGFloat, words wordsHeight: (PageRoom.Words, CGFloat) -> CGFloat) {
      func asked(_ what: String, _ height: () -> CGFloat) -> CGFloat {
        guard YearProbe.counts else { return height() }
        let at = CACurrentMediaTime()
        defer { Asked.tell(Thread.isMainThread ? what : what.uppercased(), width, 1, (CACurrentMediaTime() - at) * 1_000) }
        return height()
      }
      if row.height(in: width) == nil { row.take(asked("rows") { room.row.height(in: width) }, in: width) }
      if words.height(in: width) == nil { words.take(asked("words") { wordsHeight(room.words, width) }, in: width) }
    }
  }

  private struct Pass {
    let number: Int
    let pages: [LocalDay: Page]
    let width: CGFloat

    func covers(_ rest: [Page], in width: CGFloat) -> Bool { !YearProbe.wrong.contains("wrong=twice") && self.width == width && rest.allSatisfy { pages[$0.room.day]?.room == $0.room } }
  }

  private struct Held {
    var pages: [LocalDay: Page] = [:]
    var pass: Pass?
    var passes = 0
  }

  let landed: Landed
  private let held = Mutex(Held())
  private let wordsHeight: @Sendable (PageRoom.Words, CGFloat) -> CGFloat

  @MainActor init(wordsHeight: @escaping @Sendable (PageRoom.Words, CGFloat) -> CGFloat = { $0.height(in: $1) }) {
    landed = Landed()
    self.wordsHeight = wordsHeight
  }

  func heights(of rooms: [PageRoom], drawn: Set<LocalDay>, in width: CGFloat) -> (heights: [CGFloat], rest: [PageRoom]) {
    let costs = YearProbe.begins(); defer { YearProbe.ends("heights", costs) }
    let inside = Self.inside(width)
    return held.withLock { held in
      YearProbe.changes(YearProbe.counts ? rooms.compactMap { room in held.pages[room.day].flatMap { $0.room == room ? nil : (old: $0.room, new: room) } } : [])
      var rest: [PageRoom] = []
      let heights = rooms.map { room in
        var page = held.pages[room.day] ?? Page(room: room)
        if page.room != room { page = page.holding(room) }
        if drawn.contains(room.day) || YearProbe.every { page.measure(in: inside, words: wordsHeight) }
        held.pages[room.day] = page
        if !page.isMeasured(in: inside) { rest.append(room) }

        let row = page.row.height(in: inside) ?? room.row.reckoned
        return row + PageRoom.rowSpacing + (page.words.height(in: inside) ?? room.words.reckoned(in: inside))
      }
      return (heights, rest)
    }
  }

  // One pass for the pages not measured yet, unless one for them is under way. Another text, width or font is another pass, and what an
  // older one brings is thrown away. Heights that came in while the canvas is on a way would move the place it leads to, so they wait
  // until it has ended.
  func measure(_ rest: [PageRoom], in width: CGFloat, for canvas: CanvasStand) {
    guard !rest.isEmpty, let pass = pass(for: rest, in: Self.inside(width)) else { return }
    YearProbe.passes(pass.number, at: pass.width, for: pass.pages.count, in: ObjectIdentifier(canvas))

    Task.detached(priority: .userInitiated) { [self] in
      var pages = pass.pages
      for day in pass.pages.keys {
        guard isWanted(pass) else { return }
        if YearProbe.wrong.contains("wrong=onmain") { DispatchQueue.main.sync { pages[day]?.measure(in: pass.width, words: wordsHeight) } } else {
          pages[day]?.measure(in: pass.width, words: wordsHeight)
        }
      }

      if !YearProbe.wrong.contains("wrong=nowait") { await canvas.endsItsWay() }
      await land(pages, of: pass)
    }
  }

  private func pass(for rooms: [PageRoom], in width: CGFloat) -> Pass? {
    let costs = YearProbe.begins(); defer { YearProbe.ends("pass", costs) }
    return held.withLock { held in
      let rest = rooms.compactMap { held.pages[$0.day] }.filter { !$0.isMeasured(in: width) }
      guard !rest.isEmpty, held.pass?.covers(rest, in: width) != true else { return nil }

      held.passes += 1
      let pass = Pass(number: held.passes, pages: Dictionary(uniqueKeysWithValues: rest.map { ($0.room.day, $0) }), width: width)
      held.pass = pass
      return pass
    }
  }

  private func isWanted(_ pass: Pass) -> Bool { YearProbe.wrong.contains("wrong=stale") || held.withLock { $0.pass?.number == pass.number } }

  @MainActor private func land(_ pages: [LocalDay: Page], of pass: Pass) {
    let isWanted = held.withLock { held in
      guard held.pass?.number == pass.number || YearProbe.wrong.contains("wrong=stale") else { return false }
      held.pass = nil
      for (day, page) in pages where held.pages[day]?.room == page.room { held.pages[day] = page }
      return true
    }
    YearProbe.lands(pass.number, at: pass.width, taken: isWanted)
    if isWanted { landed.count += 1 }
  }

  // The layout asks for one width twice, a rounding error apart, so it is taken to the hundredth of a point.
  fileprivate static func inside(_ width: CGFloat) -> CGFloat { YearProbe.wrong.contains("wrong=unrounded") ? width - 2 * PageRoom.margin : ((width - 2 * PageRoom.margin) * 100).rounded() / 100 }

  // Only what the journal still says is held: a page deleted, signed out or written over by another account's takes its words along.
  func keep(_ pages: [JournalRoom.Day]) {
    let costs = YearProbe.begins(); defer { YearProbe.ends("keep", costs) }
    let bodies = Dictionary(uniqueKeysWithValues: pages.map { ($0.day, $0.document.body) })
    held.withLock { held in
      let were = held.pages.count
      held.pages = held.pages.filter { day, page in YearProbe.byDay ? bodies[day] != nil : bodies[day] == page.room.words.text }
      YearProbe.keeps(were, held.pages.count, of: pages.count)
      if held.pass?.pages.allSatisfy({ day, page in bodies[day] == page.room.words.text }) == false { held.pass = nil }
    }
  }
}

// The pages near the screen, which alone are drawn.
@MainActor @Observable final class NearPages {
  @ObservationIgnored private let _$observationRegistrar = DidSetRegistrar()
  fileprivate(set) var days: Set<LocalDay> = []
}

// Where the canvas stands over its pages: which of them are near the screen, and what is being read, which stays where the reader has it
// while pages come in, grow or go. A plain reference, so a scroll draws nothing anew.
@MainActor final class CanvasStand {
  // What the reader has before them: the end of the canvas, or a page, today's under all the others included.
  private enum Read { case end, today, earlier(LocalDay) }
  // A way the canvas was sent on, by a glide or a cut, and every offset it has ended at so far: pages that come in, grow or go on the
  // way move its place. It has set out once the canvas moves by more than its pages do.
  // A way asked for from a sheet that sinks with it is under way until that stands lowered, `sheet` tall, and `covered` is what covered the foot
  // as it was asked for: by that SwiftUI aims a glide.
  private struct Way { let place: CanvasPlace; let edge: UnitPoint; let glides: Bool; let sheet: CGFloat; let covered: CGFloat; var ends: [CGFloat] = []; var hasSetOut = false; var hasArrived = false }

  // The pages within a screen of what shows and the next one on either side, so whoever reads on from page to page always comes to one
  // that is mounted.
  let near = NearPages()
  nonisolated let places = PageStack.Places()
  // The way the canvas was sent on last, until it stands where the way leads or a finger takes it, and how many there have been.
  private var way: Way? { didSet { if way == nil, oldValue != nil { YearProbe.wayIsOver() } } }
  private var ways = 0
  var phase = ScrollPhase.idle { didSet { Passages.phase(phase); if phase == .tracking || phase == .interacting { YearProbe.write(isHeld ? "finger" : "missed", way != nil) }; if isHeld, !YearProbe.wrong.contains("wrong=finger") { way = nil } } }
  fileprivate weak var ground: CanvasGround.Ground?
  private var read = Read.end
  // What shows of the canvas.
  private var shown = CGRect.zero
  // The places the canvas last stood over, and where. It has stood nowhere until it is first laid out.
  private var stoodOver: [PagePlace]?
  private var stoodAt: CGFloat = 0

  // By the scroll view's word: SwiftUI's phase tells of no finger while the system scrolls under one, as for the keyboard (iOS 27.0).
  var isHeld: Bool { YearProbe.wrong.contains("wrong=phase") ? phase == .tracking || phase == .interacting : ground?.scroll?.isTracking == true || YearProbe.wrong.contains("cure=state") && ground?.scroll?.isDragging == true && ground?.scroll?.isDecelerating == false || YearProbe.wrong.contains("cure=pan") && [.began, .changed].contains(ground?.scroll?.panGestureRecognizer.state) }

  // Whether a way to this place glides: every one to today's page does, and one to a page near the screen.
  func isNear(_ place: CanvasPlace) -> Bool { !YearProbe.wrong.contains("wrong=cuts") && (YearProbe.wrong.contains("wrong=glides") || place.earlierDay.map(near.days.contains) ?? true) }

  // The way is seen to its end whether or not somebody waits for it. Whoever asks for one has said last where the canvas is to go, so a
  // finger that still holds it lets go.
  func setOut(for place: CanvasPlace, to edge: UnitPoint, glides: Bool, from sheet: CGFloat = .infinity) {
    let waits = YearProbe.wrong.contains("wrong=waits")
    if isHeld, !waits, !YearProbe.wrong.contains("wrong=held"), let finger = ground?.scroll?.panGestureRecognizer {
      if let scroll = ground?.scroll { YearProbe.lets(scroll, true) }
      finger.isEnabled = false
      if !YearProbe.wrong.contains("wrong=off") { finger.isEnabled = true }
      if let scroll = ground?.scroll { YearProbe.lets(scroll, false) }
    }

    ways += YearProbe.wrong.contains("wrong=anew") ? 0 : 1
    guard !isHeld || !waits else {
      if YearProbe.wrong.contains("wrong=refused") { return }
      let asked = ways, frames = DrawnFrames()
      Task {
        while isHeld { await frames.next() }
        if let scroll = ground?.scroll { YearProbe.goes(scroll) }
        frames.stop()
        if ways == asked || YearProbe.wrong.contains("wrong=first") { setOut(for: place, to: edge, glides: glides, from: sheet) }
      }
      return
    }

    if way == nil || !YearProbe.wrong.contains("wrong=replaced") { way = Way(place: place, edge: edge, glides: glides, sheet: sheet, covered: ground?.scroll?.adjustedContentInset.bottom ?? 0, ends: YearProbe.anew && way?.place == place ? way?.ends ?? [] : []) }
    if !YearProbe.wrong.contains("wrong=unwatched") { Task { await endsItsWay() } }
  }

  // Returns once the canvas lies over no more than this foot, or after sixty frames. A glide under way as the foot changes was aimed at the
  // middle of what showed before, and the system leaves the canvas without the bar's room (iOS 27.0).
  func lies(overAtMost foot: CGFloat) async {
    let frames = DrawnFrames()
    defer { frames.stop() }
    for waited in 0..<60 {
      guard let scroll = ground?.scroll, scroll.contentInset.bottom - foot >= 1, !Task.isCancelled else { return Passages.lay(waited) }
      if YearProbe.looks { try? await Task.sleep(for: .milliseconds(16)) } else { await frames.next() }
    }
    Passages.lay(60)
  }

  func letsGo() {
    guard isHeld, let finger = ground?.scroll?.panGestureRecognizer else { return }
    finger.isEnabled = false; finger.isEnabled = true
  }

  // Returns once the canvas is on no way: neither on one it was sent on, nor on one of the system's own, let go of by a finger or
  // taken by the clock or a key, by the scroll view's word. The ground is laid out for every frame, and only there a way of ours is
  // found to be over: before the layout the journal's pages may have changed and stand elsewhere. A glide that has not set out
  // after sixty frames becomes a cut, for SwiftUI loses one asked for as the pages change (iOS 18.6, 26.5, 27.0 and 27.2). Any
  // other way that stands still as long short of its place is over: the clock or a key has taken the canvas elsewhere. One that has
  // left the screen is on no way.
  func endsItsWay() async {
    let frames = DrawnFrames()
    defer { frames.stop() }
    var stood = (shown, ways), still = 0
    while isOnItsWay {
      if YearProbe.wrong.contains("wrong=outside"), let scroll = ground?.scroll { _ = arrives(in: scroll) }
      ground?.setNeedsLayout()
      await frames.next()
      still = (shown, ways) == stood ? still + 1 : 0
      stood = (shown, ways)
      guard still == Passages.limit, !YearProbe.wrong.contains("wrong=limit") else { continue }
      Passages.stoodSixty()
      guard let way, way.glides, !way.hasSetOut || YearProbe.wrong.contains("wrong=again"), !YearProbe.wrong.contains("wrong=lost") else { break }
      setOut(for: way.place, to: way.edge, glides: false, from: way.sheet)
    }
    way = nil
  }

  // Whether the way has brought the canvas where it leads, and with that the way is over. A cut is made here, also where the canvas
  // stands there but still rolls, for the next step of a fling or of the clock's way would take it on. A glide is SwiftUI's, which
  // takes its last step to where the way ended a frame before, and the pages measured since have moved that on: a canvas at rest at an
  // end the way has had goes on to the one it has now.
  private func arrives(in scroll: UIScrollView) -> Bool {
    guard !YearProbe.wrong.contains("wrong=arrives"), let way, let end = end(of: way, in: scroll) else { return false }
    let stands = scroll.contentOffset.y
    Passages.wayIs(end, way.ends, stands, phase)
    if YearProbe.anew { return arrives(way, at: end, in: scroll) }
    guard abs(end - stands) >= 1 || (way.glides ? YearProbe.foot && phase != .idle : rolls) && !YearProbe.wrong.contains("wrong=over") else { if !YearProbe.wrong.contains("wrong=goes") { self.way = nil }; return true }

    if way.ends.last != end { self.way?.ends.append(end) }
    guard !way.glides && !YearProbe.wrong.contains("wrong=cut") || !YearProbe.wrong.contains("wrong=last") && phase == .idle && way.ends.contains(where: { abs($0 - stands) < 1 }) else { return false }
    YearProbe.cuts(scroll, way.glides)
    if YearProbe.wrong.contains("wrong=rolls") { scroll.contentOffset.y = end } else { scroll.setContentOffset(CGPoint(x: scroll.contentOffset.x, y: end), animated: false) }
    return true
  }

  // As `arrives(in:)`, with the candidate `anew`. A glide has arrived once SwiftUI has ended it: one aimed under a larger cover may roll over its place.
  private func arrives(_ way: Way, at end: CGFloat, in scroll: UIScrollView) -> Bool {
    let stands = scroll.contentOffset.y
    if abs(end - stands) < 1, way.glides ? phase == .idle : !rolls {
      guard scroll.contentInset.bottom > way.sheet + 1 else { self.way = nil; return true }
      Passages.waits(way.hasArrived)
      if way.ends.last != end { self.way?.ends.append(end) }
      self.way?.hasArrived = true
      return true
    }

    if way.glides, let aimed = self.end(of: way, in: scroll, over: way.covered), !way.ends.contains(aimed) { self.way?.ends.append(aimed) }
    if way.ends.last != end { self.way?.ends.append(end) }
    let rests = phase == .idle && way.ends.contains(where: { abs($0 - stands) < 1 }) && scroll.adjustedContentInset.bottom == way.covered
    guard !way.glides && !way.hasArrived || rests else { return false }
    YearProbe.cuts(scroll, way.glides)
    scroll.setContentOffset(CGPoint(x: scroll.contentOffset.x, y: end), animated: false)
    return true
  }

  // Whether a way from a sheet still leads the canvas, or has led it to where it stands: nobody else has moved it from there.
  var goesOnFromASheet: Bool {
    guard YearProbe.anew, let way, way.sheet < .infinity, !isHeld, let scroll = ground?.scroll else { return false }
    let stands = scroll.contentOffset.y, goesOn = phase == .animating || !way.hasSetOut || way.ends.contains { abs($0 - stands) < 1 }
    Passages.asksAnew(goesOn)
    return goesOn
  }

  var isOnItsWay: Bool { (ground?.scroll != nil || YearProbe.wrong.contains("wrong=gone")) && (way != nil || rolls) }

  // A finger's throw or a way of the system's own takes the canvas on.
  private var rolls: Bool {
    guard let scroll = ground?.scroll, !isHeld else { return false }
    return scroll.isDecelerating || scroll.isScrollAnimating
  }

  // Where the canvas stands as the way ends, with its pages placed as they are now. A place beyond the canvas's end is its end.
  private func end(of way: Way, in scroll: UIScrollView, over foot: CGFloat? = nil) -> CGFloat? {
    if way.place == .today { return end(of: scroll) }
    guard let mark = places.mark, mark.place == way.place else { return nil }

    let covered = scroll.adjustedContentInset, shows = YearProbe.anew ? max(0, scroll.bounds.height - covered.top - (foot ?? covered.bottom)) : scroll.bounds.height - covered.top - covered.bottom
    return reachable(JournalScreen.canvasTop + mark.top - covered.top + way.edge.y * (mark.bottom - mark.top - shows), in: scroll)
  }

  // The canvas has rolled, and the pages it comes to are mounted at once: iOS 18 draws a page that comes near only as the ground is laid
  // out a frame too late, and the screen stands empty for that frame. A canvas that leaves its end has a page being read from here on,
  // which one that comes in within the same frame leaves in place. Once the journal's pages have changed, SwiftUI may tell of a place
  // the reader is not taken to, where the page being read is not mounted. The ground sees to those, since it holds the reader first
  // (`aPhoneThatOpensAndClosesKeepsTheReadersPlace`, `smallerTextLeavesTheReaderInPlace`).
  func scrolled(to shown: CGRect) {
    let costs = YearProbe.begins(); defer { YearProbe.ends("scrolled", costs) }
    YearProbe.step("told"); YearProbe.film.told = Double(shown.minY); YearProbe.film.toldShows = shown
    self.shown = shown
    YearProbe.finger(ground?.scroll?.isTracking == true, ground?.scroll?.isDragging == true, phase == .tracking || phase == .interacting)
    if YearProbe.traces, let scroll = ground?.scroll { print("TRACE told", Int(shown.minY), "to", Int(shown.maxY), "stands", Int(scroll.contentOffset.y), "of", Int(scroll.contentSize.height), "stood at", Int(stoodAt), "pages as they stood", places.last == stoodOver, "way", way != nil) }
    if let stoodOver, places.last == stoodOver, let scroll = ground?.scroll {
      if !YearProbe.wrong.contains("wrong=left") { note(stoodOver, in: scroll) }
      if !YearProbe.late { mount(stoodOver) }
    } else if YearProbe.wrong.contains("wrong=elsewhere") { mount(stoodOver ?? []) }
    ground?.setNeedsLayout()
  }

  // The canvas has scrolled, or its pages have come to other places. The page being read is held first, so the pages near the screen
  // are those around the reader, not those an older page would have pushed there.
  fileprivate func stands(in scroll: UIScrollView?) {
    let costs = YearProbe.begins(); defer { YearProbe.ends("stands", costs) }
    let pages = places.last
    if let scroll {
      let came = scroll.contentOffset.y
      if !arrives(in: scroll) { hold(pages, in: scroll) }
      // The scroll view's own word: of two moves within a frame SwiftUI may tell the first alone.
      if YearProbe.wrong.contains("wrong=untold") { shown.origin.y += scroll.contentOffset.y - came } else { shown = scroll.bounds }
      note(pages, in: scroll)
    }
    stoodOver = pages
    if scroll != nil || !YearProbe.wrong.contains("wrong=hole") { mount(pages) }
  }

  // As its pages change the canvas goes with the page being read, in the same frame. It goes from where it stood if by now the system has
  // taken it to its end: a canvas grown too short for where it stood, as on a phone being opened or with smaller text, or one moved just
  // before its pages changed (iOS 27.0). A canvas at rest at its end stays there: of two changes in a turn SwiftUI follows the first
  // alone (iOS 18.6). One that a finger or a way takes from its end goes with today's page. SwiftUI's glide moves its own end by as much
  // as the canvas moves under it (iOS 26.5 and 27.0), so where that end comes to counts as one of the way's ends.
  private func hold(_ pages: [PagePlace], in scroll: UIScrollView) {
    guard !YearProbe.wrong.contains("wrong=barhold"), let stoodOver, pages != stoodOver else { return }

    if case .end = read, !isHeld || YearProbe.wrong.contains("wrong=pulls"), !isOnItsWay || YearProbe.wrong.contains("wrong=drags") {
      if !YearProbe.wrong.contains("wrong=follows"), !isAtEnd(scroll) { scroll.contentOffset.y = end(of: scroll) }
    } else if let stood = top(of: read, in: stoodOver), let stands = top(of: read, in: pages), stands != stood || !YearProbe.wrong.contains("wrong=end") {
      let wasTakenToItsEnd = (isAtEnd(scroll) || stoodAt > end(of: scroll) && !YearProbe.wrong.contains("wrong=short")) && !YearProbe.wrong.contains("wrong=taken")
      let place = (wasTakenToItsEnd ? stoodAt : scroll.contentOffset.y) + stands - stood, stays = YearProbe.wrong.contains("wrong=beyond") ? place : reachable(place, in: scroll)
      if let end = way?.ends.last, !YearProbe.wrong.contains("wrong=along") { way?.ends.append(end + stays - scroll.contentOffset.y) }
      if stays != scroll.contentOffset.y, way != nil || !YearProbe.wrong.contains("wrong=adrift") { scroll.contentOffset.y = stays }
    }
  }

  // What is being read, and where the canvas stands over it.
  private func note(_ pages: [PagePlace], in scroll: UIScrollView) {
    if pages == stoodOver || YearProbe.wrong.contains("wrong=carried"), scroll.contentOffset.y != stoodAt { way?.hasSetOut = true }
    stoodAt = scroll.contentOffset.y
    let top = stoodAt + (YearProbe.readsFromTheScreensEdge ? 0 : scroll.adjustedContentInset.top) - JournalScreen.canvasTop
    read = isAtEnd(scroll) ? .end : pages.first { $0.bottom > top }.map { .earlier($0.day) } ?? .today
  }

  // The canvas stands neither before its beginning nor beyond its end.
  private func reachable(_ offset: CGFloat, in scroll: UIScrollView) -> CGFloat {
    min(max(offset, -scroll.adjustedContentInset.top), end(of: scroll))
  }

  private func isAtEnd(_ scroll: UIScrollView) -> Bool { scroll.contentOffset.y > end(of: scroll) - 1 }

  private func end(of scroll: UIScrollView) -> CGFloat {
    let covered = scroll.adjustedContentInset
    return max(-covered.top, scroll.contentSize.height + covered.bottom - scroll.bounds.height)
  }

  // Where the canvas comes to a place none of whose pages was mounted, as a finger on the scroll indicator takes it, the pages that show
  // are mounted in that frame and those around them with the next, so none is made only to be passed.
  private func mount(_ pages: [PagePlace]) {
    let shown = shown.offsetBy(dx: 0, dy: -JournalScreen.canvasTop)
    let showing = Set(pages.filter { $0.bottom > shown.minY && $0.top < shown.maxY }.map(\.day))
    if !YearProbe.allAtOnce, !near.days.isEmpty, !showing.isEmpty || YearProbe.wrong.contains("wrong=tall"), near.days.isDisjoint(with: showing) { ground?.layOutWithTheNextFrame() }

    let first = pages.firstIndex { $0.bottom > shown.minY - shown.height } ?? pages.count
    let last = pages.lastIndex { $0.top < shown.maxY + shown.height } ?? -1
    let around = Set(pages[max(0, first - 1)..<min(pages.count, last + 2)].map(\.day))
    let come = ground?.waitsForTheNextFrame == true ? showing : around
    guard !YearProbe.wrong.contains("wrong=barmount") || way == nil, come != near.days else { return }
    if YearProbe.traces { print("TRACE mounts", come.min()?.text ?? "none", "to", come.max()?.text ?? "none", "where", near.days.min()?.text ?? "none", "to", near.days.max()?.text ?? "none", "stood") }
    YearProbe.step("near " + String(come.subtracting(near.days).count) + " more")
    withTransaction(\.disablesAnimations, !YearProbe.wrong.contains("wrong=bartransaction")) { near.days = come }
  }

  private func top(of page: Read, in pages: [PagePlace]) -> CGFloat? {
    switch page {
    case .end, .today: pages.last.map { $0.bottom + JournalScreen.pageSpacing } ?? 0
    case .earlier(let day): pages.first { $0.day == day }?.top
    }
  }
}

// The frames as they are drawn, for somebody who waits for one after another.
@MainActor final class DrawnFrames: NSObject {
  private var link: CADisplayLink?
  private var waiting: CheckedContinuation<Void, Never>?

  func next() async {
    if link == nil {
      link = CADisplayLink(target: self, selector: #selector(came))
      link?.add(to: .main, forMode: .common)
    }
    await withCheckedContinuation { waiting = $0 }
  }

  @objc private func came() {
    waiting?.resume()
    waiting = nil
  }

  func stop() { link?.invalidate() }
}

// Lies under the pages, so it is laid out in the same frame as they are, and finds the scroll view they are in. Where there is none
// to find, pages that come in move the page being read, and nothing else is lost.
struct CanvasGround: UIViewRepresentable {
  final class Ground: UIView {
    let canvas: CanvasStand

    init(_ canvas: CanvasStand) {
      self.canvas = canvas
      super.init(frame: .zero)
      isUserInteractionEnabled = false
      canvas.ground = self
    }
    required init?(coder: NSCoder) { nil }

    var scroll: UIScrollView? {
      var above = superview
      while above != nil && !(above is UIScrollView) { above = above?.superview }
      return above as? UIScrollView
    }

    override func layoutSubviews() {
      super.layoutSubviews()
      YearProbe.step("ground")
      YearProbe.time("ground") { canvas.stands(in: scroll) }
    }

    private var nextFrame: CADisplayLink?
    var waitsForTheNextFrame: Bool { nextFrame != nil }

    func layOutWithTheNextFrame() {
      guard nextFrame == nil else { return }
      let link = CADisplayLink(target: self, selector: #selector(nextFrameCame))
      link.add(to: .main, forMode: .common)
      nextFrame = link
    }

    @objc private func nextFrameCame() {
      nextFrame?.invalidate()
      nextFrame = nil
      setNeedsLayout()
    }
  }

  let canvas: CanvasStand

  func makeUIView(context: Context) -> Ground { Ground(canvas) }
  func updateUIView(_ ground: Ground, context: Context) {}
}
