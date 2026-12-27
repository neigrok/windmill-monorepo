import SwiftUI
import UIKit
import Synchronization

// Where an earlier page stands, in points from the top of the pages.
nonisolated struct PagePlace: Equatable, Sendable {
  let day: LocalDay
  let top: CGFloat
  let bottom: CGFloat
}

// The pages one under another, each in its room, which its content alone decides: so a page is as tall away from the screen as on it,
// and none is asked for its size. It leaves word of where it has put them.
nonisolated struct PageStack: Layout {
  final class Places: Sendable {
    private let held = Mutex<[PagePlace]>([])
    var last: [PagePlace] { held.withLock { $0 } }

    func tell(_ pages: [PagePlace]) { held.withLock { $0 = pages } }
  }

  // Whose page a view is. Only the pages near the screen are views, and the stack is as tall as all of them.
  struct Day: LayoutValueKey { static let defaultValue: LocalDay? = nil }
  // Where the canvas is led: a page, or a line so far down in it. An empty view of its own marks the place, for a glide to a page of a
  // list that others enter and leave on the way ends elsewhere (iOS 27).
  struct Led: LayoutValueKey { static let defaultValue: Place? = nil; struct Place: Equatable, Sendable { let day: LocalDay; var line: CGFloat? } }

  let rooms: [PageRoom]
  let heights: PageHeights
  // How many passes of heights have come in: another number is another layout.
  let passes: Int
  let places: Places

  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
    let width = proposal.replacingUnspecifiedDimensions().width
    return CGSize(width: width, height: placed(subviews, in: width).last?.bottom ?? 0)
  }

  func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
    let pages = placed(subviews, in: bounds.width)
    heights.measureTheRest(of: rooms, in: bounds.width)
    let places = Dictionary(uniqueKeysWithValues: pages.map { ($0.day, $0) })
    for subview in subviews {
      guard let page = (subview[Day.self] ?? subview[Led.self]?.day).flatMap({ places[$0] }) else { subview.place(at: bounds.origin, proposal: .zero); continue }
      if let line = subview[Led.self]?.line {
        subview.place(at: CGPoint(x: bounds.minX, y: bounds.minY + page.top + line), proposal: ProposedViewSize(width: bounds.width, height: 1))
        continue
      }
      subview.place(at: CGPoint(x: bounds.minX, y: bounds.minY + page.top), proposal: ProposedViewSize(width: bounds.width, height: page.bottom - page.top))
    }
    self.places.tell(pages)
  }

  // Before the screen's own width the system asks at 0 and at 48, the margins alone, each time the room opens (iOS 18.6 and 27.2):
  // no page stands there, and none is measured for it.
  private func placed(_ subviews: Subviews, in width: CGFloat) -> [PagePlace] {
    guard width > 2 * PageRoom.margin else { return [] }

    let mounted = Set(subviews.compactMap { $0[Day.self] })
    var top: CGFloat = 0
    return zip(rooms, heights.heights(of: rooms, mounted: rooms.map { mounted.contains($0.day) }, in: width)).map { room, height in
      let page = PagePlace(day: room.day, top: top, bottom: top + height)
      top = page.bottom + JournalScreen.pageSpacing
      return page
    }
  }
}

// How tall the pages of the canvas are. Measuring a page's words costs, and a journal grows, so a layout measures the pages it mounts
// alone and reckons the rest from how long they are. One pass away from the main thread then measures those, and they come in once,
// together. Nobody but the heights knows which of the two a height is. The journal holds them, so the room opened again measures nothing.
nonisolated final class PageHeights: Sendable {
  // Told when a pass has come in, for whoever lays the pages out.
  @MainActor @Observable final class Passes { fileprivate(set) var count = 0 }

  private struct Page { let room: PageRoom; let width: CGFloat; let height: CGFloat }
  private struct Pass: Equatable { let rooms: [PageRoom]; let width: CGFloat }
  private struct Held { var pages: [LocalDay: Page] = [:]; var pass: Pass? }

  let passes: Passes
  // The canvas the pages stand on.
  @MainActor weak var canvas: CanvasStand?
  private let held = Mutex(Held())
  private let measure: @Sendable (PageRoom, CGFloat) -> CGFloat

  @MainActor init(measure: @escaping @Sendable (PageRoom, CGFloat) -> CGFloat = { $0.height(in: $1) }) { (self.measure, passes) = (measure, Passes()) }

  func heights(of rooms: [PageRoom], mounted: [Bool], in width: CGFloat) -> [CGFloat] {
    let inside = width - 2 * PageRoom.margin
    return held.withLock { held in
      zip(rooms, mounted).map { room, isMounted in
        if let page = held.pages[room.day], page.width == inside, page.room == room { return page.height }
        guard isMounted else { return room.reckoned(in: inside) }

        let height = measure(room, inside)
        held.pages[room.day] = Page(room: room, width: inside, height: height)
        return height
      }
    }
  }

  // The pages as they stand now: one pass for them, unless it is under way. What an older pass brings is thrown away.
  func measureTheRest(of rooms: [PageRoom], in width: CGFloat) {
    let inside = width - 2 * PageRoom.margin
    guard inside > 0 else { return }

    let pass = held.withLock { held -> Pass? in
      let rest = rooms.filter { room in held.pages[room.day].map { $0.width != inside || $0.room != room } ?? true }
      let pass = Pass(rooms: rest, width: inside)
      guard !rest.isEmpty, held.pass.map({ $0.width != inside || !Set(rest.map(\.day)).isSubset(of: Set($0.rooms.map(\.day))) }) ?? true else { return nil }
      held.pass = pass
      return pass
    }
    guard let pass else { return }

    Task.detached(priority: .userInitiated) { [self] in
      let measured = pass.rooms.map { Page(room: $0, width: inside, height: measure($0, inside)) }
      await comeIn(measured, by: pass)
    }
  }

  // Heights that come in while the canvas is on a way would move the place it leads to, so they wait until it has ended.
  @MainActor private func comeIn(_ measured: [Page], by pass: Pass) async {
    await canvas?.endsItsWay()
    let isNews = held.withLock { held in
      guard held.pass == pass else { return false }
      held.pass = nil
      for page in measured { held.pages[page.room.day] = page }
      return true
    }
    if isNews { passes.count += 1 }
  }

  // Only what the journal still says is held: a page deleted, signed out or written over by another account's takes its words along.
  func keep(_ pages: [JournalRoom.Day]) {
    let bodies = Dictionary(uniqueKeysWithValues: pages.map { ($0.day, $0.document.body) })
    held.withLock { held in held.pages = held.pages.filter { day, page in bodies[day] == page.room.words.text } }
  }
}

// The pages near the screen, which alone are views.
@MainActor @Observable final class NearPages {
  @ObservationIgnored private let _$observationRegistrar = DidSetRegistrar()
  fileprivate(set) var days: Set<LocalDay> = []
}

// Where the canvas stands over its pages: which of them are near the screen, and the page being read, which stays where the reader
// has it while pages come in, grow or go above it. The end of the canvas is SwiftUI's to keep (`defaultScrollAnchor`). A plain
// reference, so a scroll draws nothing anew.
@MainActor final class CanvasStand {
  private enum Read { case today, earlier(LocalDay) }

  // The pages within a screen of what shows and the next one on either side, so whoever reads on from page to page always comes to one
  // that is mounted.
  let near = NearPages()
  let places = PageStack.Places()
  // How often the canvas has been taken, by a finger or by a way to a place. Each ends the way the canvas was on.
  private(set) var taken = 0
  var phase = ScrollPhase.idle { didSet { if isHeld { take(); way = nil } } }
  fileprivate weak var ground: CanvasGround.Ground?
  // The page being read, today's under all the others included, unless the canvas is at its end.
  private var read: Read?
  // What shows of the canvas.
  private var shown = CGRect.zero
  // The places the canvas last stood over, and where.
  private var stoodOver: [PagePlace] = []
  private var stoodAt: CGFloat = 0

  var isHeld: Bool { phase == .tracking || phase == .interacting }

  @discardableResult func take() -> Int {
    taken += 1
    return taken
  }

  // A way the canvas was sent on, until it stands where the way leads: a page or a line so far down in it, at the edge named of what shows.
  struct Way { let day: LocalDay?; var line: CGFloat?; let edge: CGFloat }
  private(set) var way: Way?

  func setOut(on way: Way) {
    take()
    self.way = way
    if Self.mounts { mount(stoodOver) }
  }

  // Where the canvas stands at the end of the way, over the pages as they are placed now. A place beyond the canvas's end is its end.
  func end(of way: Way, in scroll: UIScrollView) -> CGFloat? {
    let first = -scroll.adjustedContentInset.top, last = max(first, scroll.contentSize.height + scroll.adjustedContentInset.bottom - scroll.bounds.height)
    guard let day = way.day else { return last }
    guard let page = places.last.first(where: { $0.day == day }) else { return nil }
    let height = way.line == nil ? page.bottom - page.top : 1
    let shows = scroll.bounds.height - scroll.adjustedContentInset.top - scroll.adjustedContentInset.bottom
    return min(max(JournalScreen.canvasTop + page.top + (way.line ?? 0) + first + way.edge * (height - shows), first), last)
  }

  static let mounts = ProcessInfo.processInfo.environment["MOUNT"] != "no"
  func stands(at way: Way) -> Bool { ground?.scroll.flatMap { scroll in end(of: way, in: scroll).map { abs(scroll.contentOffset.y - $0) < 1 } } == true }

  private func arrive() {
    guard let way, let scroll = ground?.scroll, let end = end(of: way, in: scroll) else { return }
    if abs(scroll.contentOffset.y - end) < Self.within { self.way = nil }
  }
  static let within = CGFloat(Double(ProcessInfo.processInfo.environment["WITHIN"] ?? "") ?? 1)

  // On a way it was sent on, or on one of the system's own, by the scroll view's word: let go of by a finger, the clock, a key.
  private var isOnItsWay: Bool { !isHeld && (way != nil || ground?.scroll.map { $0.isDecelerating || $0.isScrollAnimating } == true) }

  // Returns once the canvas is on no way. One that stands still for sixty frames short of its place is over, whatever kept it.
  func endsItsWay() async {
    if ProcessInfo.processInfo.environment["RULE"] == "looks" { return await rest() }
    var stood = shown, still = 0
    arrive()
    guard isOnItsWay else { return }
    for await _ in Self.drawnFrames() {
      still = shown == stood ? still + 1 : 0
      stood = shown
      arrive()
      if still == 60 { way = nil }
      if !isOnItsWay || still == 60 { return }
    }
  }

  // The frames as they are drawn, for as long as somebody waits for them.
  private static func drawnFrames() -> AsyncStream<Void> {
    final class Frame: NSObject { let drawn: () -> Void; init(_ drawn: @escaping () -> Void) { self.drawn = drawn }; @objc func came() { drawn() } }
    return AsyncStream(bufferingPolicy: .bufferingNewest(1)) { frames in
      let link = CADisplayLink(target: Frame { frames.yield() }, selector: #selector(Frame.came))
      link.add(to: .main, forMode: .common)
      let held = Held(link: link)
      frames.onTermination = { _ in Task { @MainActor in held.link.invalidate() } }
    }
  }
  private struct Held: @unchecked Sendable { let link: CADisplayLink }

  // The older rule: until three looks in a row have found the canvas where it stood, with no way asked for since, or a finger holds it.
  private func rest() async {
    var stood = (shown, taken), frames = 0
    while !isHeld, frames < 3 {
      try? await Task.sleep(for: .milliseconds(17))
      frames = (shown, taken) == stood ? frames + 1 : 0
      stood = (shown, taken)
    }
  }

  // The canvas has rolled, and the pages it comes to are mounted at once: iOS 18 draws a page that comes near only as the ground is laid
  // out a frame too late, and the screen stands empty for that frame. They are reckoned over the pages as they stood, for one that has
  // come in above since would put others here; the ground sees to those next. A canvas that leaves its end has a page being read from
  // here on, which one that comes in within the same frame leaves in place.
  func scrolled(to shown: CGRect) {
    self.shown = shown
    if let scroll = ground?.scroll, places.last == stoodOver { note(stoodOver, in: scroll) }
    mount(stoodOver)
    ground?.setNeedsLayout()
  }

  // The canvas has scrolled, or its pages have come to other places. The page being read is held first, so the pages near the screen
  // are those around the reader, not those an older page would have pushed there.
  fileprivate func stands(in scroll: UIScrollView?) {
    let pages = places.last
    if let scroll { hold(pages, in: scroll) }
    stoodOver = pages
    if Self.mounts { arrive() }
    mount(pages)
  }

  // The canvas goes with the page being read, in the same frame. One grown too short for where it stood is at its end by now, SwiftUI's
  // doing, so it goes from where it stood.
  private func hold(_ pages: [PagePlace], in scroll: UIScrollView) {
    if pages != stoodOver, let read, let stood = top(of: read, in: stoodOver), let stands = top(of: read, in: pages) {
      let stays = (isAtEnd(scroll) ? stoodAt : scroll.contentOffset.y) + stands - stood
      if stays != scroll.contentOffset.y { scroll.contentOffset.y = stays }
    }
    // The scroll view's own word: of two moves within a frame SwiftUI may tell the first alone.
    shown = scroll.bounds
    note(pages, in: scroll)
  }

  // Which page is being read, and where the canvas stands over it.
  private func note(_ pages: [PagePlace], in scroll: UIScrollView) {
    stoodAt = scroll.contentOffset.y
    let top = stoodAt + scroll.adjustedContentInset.top - JournalScreen.canvasTop
    read = isAtEnd(scroll) ? nil : pages.first { $0.bottom > top }.map { .earlier($0.day) } ?? .today
  }

  private func isAtEnd(_ scroll: UIScrollView) -> Bool {
    scroll.contentOffset.y + scroll.bounds.height - scroll.adjustedContentInset.bottom > scroll.contentSize.height - 1
  }

  // Where the canvas comes to a place none of whose pages was mounted, as a finger on the scroll indicator takes it, the pages that show
  // are mounted in that frame and those around them with the next, so none is made only to be passed.
  private func mount(_ pages: [PagePlace]) {
    let shown = shown.offsetBy(dx: 0, dy: -JournalScreen.canvasTop)
    let showing = Set(pages.filter { $0.bottom > shown.minY && $0.top < shown.maxY }.map(\.day))
    if !self.near.days.isEmpty, !showing.isEmpty, self.near.days.isDisjoint(with: showing) { ground?.layOutWithTheNextFrame() }

    func around(_ top: CGFloat, _ bottom: CGFloat) -> Set<LocalDay> {
      let first = pages.firstIndex { $0.bottom > top - shown.height } ?? pages.count
      let last = pages.lastIndex { $0.top < bottom + shown.height } ?? -1
      return Set(pages[max(0, first - 1)..<min(pages.count, last + 2)].map(\.day))
    }
    var near = ground?.waitsForTheNextFrame == true ? showing : around(shown.minY, shown.maxY)
    if Self.mounts, let way, let page = pages.first(where: { $0.day == way.day }) { near.formUnion(around(page.top, page.bottom)) }
    guard near != self.near.days else { return }
    withTransaction(\.disablesAnimations, true) { self.near.days = near }
  }

  private func top(of page: Read, in pages: [PagePlace]) -> CGFloat? {
    switch page {
    case .today: pages.last.map { $0.bottom + JournalScreen.pageSpacing } ?? 0
    case .earlier(let day): pages.first { $0.day == day }?.top
    }
  }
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
      canvas.stands(in: scroll)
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
