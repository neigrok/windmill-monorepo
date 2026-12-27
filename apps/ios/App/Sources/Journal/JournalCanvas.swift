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

// The pages one under another, each in its room, which its content alone decides: so a page is as tall away from the screen as on it,
// and none is asked for its size. It leaves word of where it has put them.
nonisolated struct PageStack: Layout {
  final class Places: Sendable {
    private let held = Mutex<[PagePlace]>([])
    var last: [PagePlace] { held.withLock { $0 } }

    func tell(_ pages: [PagePlace]) { held.withLock { $0 = pages } }
  }

  let rooms: [PageRoom]
  let heights: PageHeights
  let places: Places

  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
    let width = proposal.replacingUnspecifiedDimensions().width
    return CGSize(width: width, height: placed(in: width).last?.bottom ?? 0)
  }

  func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
    let pages = placed(in: bounds.width)
    for (page, subview) in zip(pages, subviews) {
      subview.place(at: CGPoint(x: bounds.minX, y: bounds.minY + page.top), proposal: ProposedViewSize(width: bounds.width, height: page.bottom - page.top))
    }
    places.tell(pages)
  }

  // Before the screen's own width the system asks at 0 and at 48, the margins alone, each time the room opens (iOS 18.6 and 27.2):
  // no page stands there, and none is measured for it.
  private func placed(in width: CGFloat) -> [PagePlace] {
    guard width > 2 * PageRoom.margin || YearProbe.wrong.contains("wrong=zero") else { Asked.tell("refused", width, rooms.count, 0); return [] }

    var top: CGFloat = 0
    return zip(rooms, heights.measured(rooms, in: width)).map { room, height in
      let page = PagePlace(day: room.day, top: top, bottom: top + height)
      top = page.bottom + JournalScreen.pageSpacing
      return page
    }
  }
}

// How tall the pages of the canvas are. The journal holds them, not the canvas, so the room opened again measures nothing. A page's
// date row and its words are measured apart, each again only when it is another: an echo count that comes measures a row, and no words.
nonisolated final class PageHeights: Sendable {
  // How tall one thing stands at the last two widths asked for: the navigation stack tries a room at a width of its own before the
  // room's, each time the room opens.
  private struct Heights<Content: Equatable & Sendable> {
    let content: Content
    private var known: [(width: CGFloat, height: CGFloat)] = []

    init(_ content: Content) { self.content = content }

    mutating func height(in width: CGFloat, measured: (Content, CGFloat) -> CGFloat) -> CGFloat {
      if let known = known.first(where: { $0.width == width }) { return known.height }

      let height = measured(content, width)
      known = known.suffix(YearProbe.wrong.contains("wrong=onewidth") ? 0 : 1) + [(width, height)]
      return height
    }
  }

  private struct Page {
    var row: Heights<PageRoom.DateRow>
    var words: Heights<PageRoom.Words>

    init(_ room: PageRoom) { (row, words) = (Heights(room.row), Heights(room.words)) }
  }

  private let held = Mutex<[LocalDay: Page]>([:])
  private let wordsHeight: @Sendable (PageRoom.Words, CGFloat) -> CGFloat

  init(wordsHeight: @escaping @Sendable (PageRoom.Words, CGFloat) -> CGFloat = { $0.height(in: $1) }) { self.wordsHeight = wordsHeight }

  func measured(_ rooms: [PageRoom], in width: CGFloat) -> [CGFloat] {
    let inside = width - 2 * PageRoom.margin
    return held.withLock { held in
      rooms.map { room in
        var page = held[room.day] ?? Page(room)
        if page.row.content != room.row { page.row = Heights(room.row) }
        // Not counting, the canvas does what the product does and no more.
        guard YearProbe.counts else {
          if page.words.content != room.words { page.words = Heights(room.words) }

          let row = page.row.height(in: inside) { $0.height(in: $1) }
          let words = page.words.height(in: inside, measured: wordsHeight)
          held[room.day] = page
          return row + PageRoom.rowSpacing + words
        }
        let was = held[room.day]
        var rowWhy: String { was == nil ? "first" : was?.row.content == room.row ? "width" : was?.row.content.echoes != room.row.echoes ? "echoes" : "size" }
        var wordsWhy: String { was == nil ? "first" : was?.words.content == room.words ? "width" : was?.words.content.font != room.words.font ? "size" : "text" }
        if page.words.content != room.words || YearProbe.wrong.contains("wrong=together") && was?.row.content != room.row { page.words = Heights(room.words) }

        let row = page.row.height(in: inside) { content, width in
          let at = CACurrentMediaTime()
          defer { Asked.tell("rows-" + rowWhy, width, 1, (CACurrentMediaTime() - at) * 1000) }
          return content.height(in: width)
        }
        let words = page.words.height(in: inside) { content, width in
          let at = CACurrentMediaTime()
          defer { Asked.tell("words-" + wordsWhy, width, 1, (CACurrentMediaTime() - at) * 1000) }
          return wordsHeight(content, width)
        }
        held[room.day] = page
        return row + PageRoom.rowSpacing + words
      }
    }
  }

  // Only what the journal still says is held: a page deleted, signed out or written over by another account's takes its words along.
  func keep(_ pages: [JournalRoom.Day]) {
    let bodies = Dictionary(uniqueKeysWithValues: pages.map { ($0.day, $0.document.body) })
    held.withLock { held in held = held.filter { day, page in YearProbe.wrong.contains("wrong=days") ? bodies[day] != nil : bodies[day] == page.words.content.text } }
  }
}

// Whether one page is near the screen. Each page watches its own, so a page that comes near draws no other again.
@MainActor @Observable final class PageNearness {
  @ObservationIgnored private let _$observationRegistrar = DidSetRegistrar()
  fileprivate(set) var isNear = false
}

// Where the canvas stands over its pages: which of them are near the screen, and the page being read, which stays where the reader
// has it while pages come in, grow or go above it. The end of the canvas is SwiftUI's to keep (`defaultScrollAnchor`). A plain
// reference, so a scroll draws nothing anew.
@MainActor final class CanvasStand {
  private enum Read { case today, earlier(LocalDay) }

  // The pages within a screen of what shows and the next one on either side, so whoever reads on from page to page always comes to one
  // that is mounted.
  private(set) var near: Set<LocalDay> = []
  private var nearness: [LocalDay: PageNearness] = [:]
  let places = PageStack.Places()
  // How often the canvas has been taken, by a finger or by a way to a place. Each ends the way the canvas was on.
  private(set) var taken = 0
  var phase = ScrollPhase.idle { didSet { if isHeld { take() } } }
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

  func nearness(of day: LocalDay) -> PageNearness {
    if let known = nearness[day] { return known }
    let first = PageNearness()
    nearness[day] = first
    return first
  }

  func scrolled(to shown: CGRect) {
    YearProbe.step("told")
    self.shown = shown
    ground?.setNeedsLayout()
  }

  // The canvas has scrolled, or its pages have come to other places. The page being read is held first, so the pages near the screen
  // are those around the reader, not those an older page would have pushed there.
  // A trial: the pages come in the very moment the canvas moves.
  fileprivate func rolled(in scroll: UIScrollView) {
    shown = scroll.bounds.inset(by: scroll.adjustedContentInset); mount(places.last)
  }
  fileprivate func stands(in scroll: UIScrollView?) {
    let pages = places.last
    // A trial: what the system moves as a picture alone, further than the pages mounted, goes there at once.
    if YearProbe.cut, let scroll, let shown = scroll.layer.presentation(), abs(shown.bounds.minY - scroll.bounds.minY) > scroll.bounds.height, scroll.layer.animationKeys()?.isEmpty == false {
      YearProbe.say(["cut", String(Int(shown.bounds.minY)), String(Int(scroll.bounds.minY))].joined(separator: " ")); scroll.layer.removeAllAnimations()
    }
    // The same as the product might have it: never under a finger or in a glide, and only further than a screen.
    if YearProbe.land, let scroll, !scroll.isTracking, !scroll.isDragging, !scroll.isDecelerating, let drawn = scroll.layer.presentation()?.bounds, abs(drawn.minY - scroll.bounds.minY) > scroll.bounds.height {
      YearProbe.say(["lands", String(Int(YearProbe.now())), "drawn", String(Int(drawn.minY)), "stands", String(Int(scroll.bounds.minY)), (scroll.layer.animationKeys() ?? []).joined(separator: "+")].joined(separator: " ")); scroll.layer.removeAllAnimations()
    }
    if let scroll { hold(pages, in: scroll) }
    mount(pages)
  }

  // The canvas goes with the page being read, in the same frame. One grown too short for where it stood is at its end by now, SwiftUI's
  // doing, so it goes from where it stood.
  private func hold(_ pages: [PagePlace], in scroll: UIScrollView) {
    let covered = scroll.adjustedContentInset, came = scroll.contentOffset.y
    var isAtEnd: Bool { scroll.contentOffset.y + scroll.bounds.height - covered.bottom > scroll.contentSize.height - 1 }
    if pages != stoodOver, let read, let stood = top(of: read, in: stoodOver), let stands = top(of: read, in: pages), stands != stood {
      scroll.contentOffset.y = (isAtEnd ? stoodAt : scroll.contentOffset.y) + stands - stood
    }
    (stoodOver, stoodAt) = (pages, scroll.contentOffset.y)
    shown.origin.y += stoodAt - came

    let top = stoodAt + covered.top - JournalScreen.canvasTop
    read = isAtEnd ? nil : pages.first { $0.bottom > top }.map { .earlier($0.day) } ?? .today
  }

  private func mount(_ pages: [PagePlace]) {
    let shown = shown.offsetBy(dx: 0, dy: -JournalScreen.canvasTop).insetBy(dx: 0, dy: -shown.height)
    let first = pages.firstIndex { $0.bottom > shown.minY } ?? pages.count
    let last = pages.lastIndex { $0.top < shown.maxY } ?? -1
    let near = Set(pages[max(0, first - 1)..<min(pages.count, last + 2)].map(\.day))
    if near != self.near { YearProbe.step("near " + String(near.subtracting(self.near).count) + " more") }
    withTransaction(\.disablesAnimations, true) {
      for day in near.subtracting(self.near) { nearness(of: day).isNear = true }
      for day in self.near.subtracting(near) { nearness(of: day).isNear = false }
    }
    self.near = near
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

    private var follows: NSKeyValueObservation?
    override func didMoveToWindow() {
      super.didMoveToWindow()
      if YearProbe.kvo { follows = scroll?.observe(\.contentOffset) { [canvas] scroll, _ in MainActor.assumeIsolated { canvas.rolled(in: scroll) } } }
    }
    override func layoutSubviews() {
      super.layoutSubviews()
      YearProbe.step("ground")
      let near = canvas.near
      canvas.stands(in: scroll)
      // A trial: whoever hosts the canvas lays it out once more where pages have come near in this very layout.
      guard YearProbe.relay, near != canvas.near else { return }
      var above = superview
      while let view = above { if String(describing: type(of: view)).contains("Hosting") { view.setNeedsLayout() }; above = view.superview }
    }
  }

  let canvas: CanvasStand

  func makeUIView(context: Context) -> Ground { Ground(canvas) }
  func updateUIView(_ ground: Ground, context: Context) {}
}
